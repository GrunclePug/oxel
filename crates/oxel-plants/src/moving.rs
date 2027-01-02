//! A tree, or a piece of one, that moves: a few stiff links with springs between
//! them, solved in one go with everything that holds, hits, floats or blows at
//! them. A step is implicit, so soil as hard as rock needs no shorter one.
//!
//! The unknowns are the speed of the lowest end and the spin of each link.
//! Everything outside acts as a force at a point of a link and says how fast it
//! falls with the speed there. Both sides of each force are added up while the
//! tree steps, and whoever asked for the step hands them on.
mod fronds;
pub(crate) mod motion;
use crate::{
    around::{Around, Bed, Flow, Form, Guest, Press},
    beam::{Chain, part},
    forest::saw::Section,
    limbs::{Limbs, RUNGS, WAYS},
    math::*,
    roots::{Roots, Strand},
    species::Tree,
    water,
};
use fronds::Crown;
pub use fronds::{Frond, Release};

const MOST: usize = 12;
const SIZE: usize = 3 + 3 * MOST;
/// Share of the critical damping in the slowest sway. Lone spruces lose 2 to
/// 5 % in their wood and roots, the wind on the needles comes on top (Milne 1991).
pub(crate) const DAMPING: f64 = 0.03;
/// Green stems yield and break at 2.4 times the strain at which that begins:
/// 15 spruces hit by a trolley, Lundström 2009.
const YIELDS: f64 = 1.4;
/// Time for which both parts of a stem whip about after it broke, s, and need the
/// steps of a blow.
const WHIPS: f64 = 0.3;
/// Wood sliding on a wet bed (Ishikawa 1989).
pub const SLIDES: f64 = 0.466;
/// Limbs hook into the ground. A guess.
const HOOKS: f64 = 0.7;
/// Damping over stiffness of the limbs that a tree lies on, s. A guess: a felled
/// spruce bounces once or twice on its crown.
const TWIGS: f64 = 0.1;
/// Share of their push that they lose while they let go, and take more while they are bent,
/// however slowly: without it a crown rocks on its limbs for half a minute. A guess.
const CREAKS: f64 = 0.3;
/// Slower than this what creaks has no way to go, m/s.
const SLOW: f64 = 0.05;
/// Share of its strength that a broken stem keeps in the fibres that still hold, while it
/// begins to fold. They part one after another. By eye, from films of green trunks.
const FIBRES: f64 = 0.3;
/// Shear strength of green wood along its grain over its rupture stress: 0.13 to 0.15 for
/// spruce, pine, birch and oak (Wood Handbook 2010, table 5-3). Fibres that are pulled
/// sideways out of a break peel off at that.
const SHEARS: f64 = 0.13;
/// Longitudinal crushing stress relative to bending rupture stress, green
/// spruce and pine (Wood Handbook 2010, tables 5–3, 5–4).
const CRUSHES: f64 = 0.45;
/// A stem splits along its rings under a shear of this share of its rupture stress: 2.6 to
/// 3.8 MPa where it broke at 44 to 63 (Lundström 2009, table 1, 15 spruces). That is less
/// than half of what small clear pieces bear, and it begins to give way at 0.91 of it.
const SPLITS: f64 = 0.058 * 0.91;
/// Shear in the middle of a round stem over its mean, from the same.
const ROUND: f64 = 1.1;
/// Of the splinters of a break this share is too thin to carry anything.
const FRAYS: f64 = 0.5;
/// Leaning farther than this, a tree has none of its roots left on the side to which it
/// fell: they were bent over the edge of the pit and broke (Coutts 1986), rad.
const TIPS: f64 = 1.13;
/// Time in which limbs spring back that nothing holds any more, s.
const SPRINGS: f64 = 0.15;
/// One of eight sides of a root plate against a body: stiffness, N/m, and the load under
/// which its soil crumbles, N. As firm soil under a boot of a tenth of a square metre.
const CLOD: [f64; 2] = [2e5, 1.5e4];
/// Ground as in `roots`, Pa/m.
const SOIL: f64 = crate::roots::SOIL_PA_M;
/// Share of crown drag left on bare branches once leaves or needles are stripped.
const BARE_DRAG: f64 = 0.5;

#[derive(Clone, Debug)]
pub struct Link {
    /// Height on the tree at which it begins, and its length, m.
    pub from: f64,
    pub long: f64,
    pub mass: f64,
    /// Mass of its limbs and leaves alone.
    pub crown: f64,
    /// Its centre above its lower end, and the inertia about that, across and
    /// along the stem.
    centre: f64,
    inertia: [f64; 2],
    /// Spring in the joint below it, N m/rad, and the moment at which its wood
    /// yields. It breaks after `YIELDS` times the turn at which that began.
    spring: f64,
    yields: f64,
    /// Turn that stays, in the axes of the link below, and the most of it so far. A stem that
    /// whips to and fro is bent no farther by each swing, so it does not add up.
    set: DVec3,
    bent: f64,
    /// The part of that which strains no fibre: half of it where the stem split along its rings,
    /// and all of it once the stem broke somewhere else, which spares the rest.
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
/// Limbs of one height and side, or a side of the plate, that something presses. It is found
/// at the start of a step and stays the same place on the link until the end of it.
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
    /// Distance from the stem axis where the load acts on the branch, m (0 uses the branch tip).
    lever: f64,
    /// Speed of the shape there, whose it is, and the grip on it.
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
/// Shares of a plate in its pit that go along with the foot, and of its inertia that turn with
/// it. Its rim bends and lags: films of 15 blows show 0.7 of its volume follow, smaller in all
/// three ways (Lundström 2009). And on the side to which it leans it folds at 0.7 of its radius
/// (Lundström 2007), which leaves 0.85 of the area and 0.67 of what resists a turn.
const FOLLOWS: [f64; 2] = [0.7 * 0.85, 0.55 * 0.67];
/// A tipped plate stays with its lower side within a quarter of its radius of
/// where it grew. Farther than this share it has left its pit.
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
    /// From the axis to where a sawn butt stands on its stump. A notch takes the
    /// wood on the side to which it shall fall.
    pub stands: DVec3,
    /// Wood that still connects the two sides of a saw cut.
    pub(crate) sawn: Option<Section>,
    /// Strength of this one's wood over that of its species.
    pub tough: f64,
    /// Added up since the last `begin`, N s: from the roots, with the moment
    /// about the foot's home, from gravity, wind and water.
    pub books: Books,
    /// Time for which it still whips about, s.
    whips: f64,
    top: Touch,
    bumps: Vec<Bump>,
    combs: Vec<Comb>,
    fronds: Option<Box<Crown>>,
    /// What other trees gave to each link since the last step: impulse, N s, and its moment
    /// about the middle of the link.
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
    /// The stem broke since. Its parts are not as deep in there as the whole was, but
    /// they have come out of the dent as far.
    parted: bool,
}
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
            set: DVec3::ZERO,
            bent: 0.,
            spared: DVec3::ZERO,
            turn: DQuat::IDENTITY,
            spin: DVec3::ZERO,
            limbs: Limbs::new(tree, from, long),
            press: [DVec3::ZERO; WAYS],
            leaves: 1.,
            tear: None,
            touch: Default::default(),
            brush: Touch::default(),
            hooks: [DVec3::ZERO; WAYS],
            wet: DVec3::ZERO,
        }
    }
    pub fn axis(&self) -> DVec3 {
        self.turn * DVec3::Y
    }
    /// Take the plate in.
    fn joined(&mut self, mass: f64, centre: f64, inertia: [f64; 2]) {
        let all = self.mass + mass;
        let mid = (self.mass * self.centre + mass * centre) / all;
        let far = self.mass * (self.centre - mid).powi(2) + mass * (centre - mid).powi(2);
        self.inertia = [
            self.inertia[0] + inertia[0] + far,
            self.inertia[1] + inertia[1],
        ];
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
    /// The rest of it, kg: it weighs on the foot and does not go along at once.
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
/// Sum of the forces on a link, their moment about its lower end, and how both
/// fall with the speed of that end and with its spin.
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
    /// Cholesky. False where the matrix is not positive.
    fn factor(&mut self) -> bool {
        let (n, a) = (self.n, &mut self.a);
        for i in 0..n {
            for j in 0..=i {
                let (upper, lower) = a.split_at_mut(i);
                let row = &mut lower[0];
                let other = if j < i { &upper[j][..j] } else { &[][..] };
                if j < i {
                    let s: f64 = row[..j].iter().zip(other).map(|(x, y)| x * y).sum();
                    row[j] = (row[j] - s) / upper[j][j];
                } else {
                    let s: f64 = row[..i].iter().map(|x| x * x).sum();
                    let rest = row[i] - s;
                    if rest <= 0. || !rest.is_finite() {
                        return false;
                    }
                    row[i] = rest.sqrt();
                }
            }
        }
        true
    }
    fn solve(&mut self) -> bool {
        if !self.factor() {
            return false;
        }
        Self::answer(&self.a, &mut self.b[..self.n]);
        true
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
    pub(crate) fn response(&self, dt: f64, around: &Around, cables: &[Cable]) -> Option<Response> {
        let u = self.unknowns();
        let p = self.pose(&u, 0.);
        let mut s = Box::new(System::new(self.links.len()));
        self.masses(&p, &u, &u, dt, &mut s);
        // The wheel adds a turn without changing the permanent bend.
        // It must pay for the elastic energy of that turn, up to dt
        // times the change in spin. Only the next stem solve can let
        // the joint yield and keep the part of the bend that stays.
        for (i, l) in self.links.iter().enumerate().skip(1) {
            s.couple(i, dt * dt.max(self.lag) * l.spring * DMat3::IDENTITY);
        }
        self.outside(&p, dt, around, &[], cables, &mut s);
        s.factor().then(|| Response {
            system: s,
            arms: p.reach[..self.links.len()].to_vec(),
        })
    }
}
impl Response {
    /// A push on a link also acts at the top of every link below it.
    /// The first answer is the speed of the foot. The rest are spins.
    pub(crate) fn take(
        &self,
        i: usize,
        arm: DVec3,
        push: DVec3,
    ) -> impl Iterator<Item = DVec3> + use<> {
        let mut rhs = [0.; SIZE];
        rhs[..3].copy_from_slice(&push.to_array());
        for (n, r) in self.arms[..i].iter().copied().chain([arm]).enumerate() {
            rhs[3 * n + 3..3 * n + 6].copy_from_slice(&r.cross(push).to_array());
        }
        System::answer(&self.system.a, &mut rhs[..self.system.n]);
        (0..self.system.n)
            .step_by(3)
            .map(move |row| DVec3::from_slice(&rhs[row..]))
    }
    pub(crate) fn mobility(&self, i: usize, arm: DVec3) -> DMat3 {
        let speed = |force| {
            let mut du = self.take(i, arm, force);
            let foot = du.next().expect("the speed of the foot");
            self.arms[..i]
                .iter()
                .copied()
                .chain([arm])
                .zip(du)
                .fold(foot, |v, (r, w)| v + w.cross(r))
        };
        DMat3::from_cols(speed(DVec3::X), speed(DVec3::Y), speed(DVec3::Z))
    }
}

/// Where the links are at the end of a step.
struct Pose {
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
    /// A trunk that nothing holds, its thick end at a place. `turn` takes the
    /// vertical to where it points.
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
        let links = chain
            .joints
            .windows(2)
            .zip(chain.spring)
            .map(|(w, spring)| Link {
                turn,
                ..Link::new(tree, w[0], w[1] - w[0], spring)
            })
            .collect();
        Self {
            tree: *tree,
            links,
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
            turn: [DQuat::IDENTITY; MOST],
            foot: [DVec3::ZERO; MOST + 1],
            reach: [DVec3::ZERO; MOST],
            speed: [DVec3::ZERO; MOST + 1],
            spin: [DVec3::ZERO; MOST],
        };
        p.speed[0] = dvec3(u[0], u[1], u[2]);
        p.foot[0] = self.at + dt * p.speed[0];
        for (i, l) in self.links.iter().enumerate() {
            let w = dvec3(u[3 + 3 * i], u[4 + 3 * i], u[5 + 3 * i]);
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
        u[..3].copy_from_slice(&self.speed.to_array());
        for (i, l) in self.links.iter().enumerate() {
            u[3 + 3 * i..6 + 3 * i].copy_from_slice(&l.spin.to_array());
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
        let i = self
            .links
            .iter()
            .rposition(|l| l.from <= z)
            .unwrap_or_default();
        (i, (z - self.links[i].from).clamp(0., self.links[i].long))
    }
    /// Place and speed of a point of the stem.
    pub fn point(&self, z: f64) -> [DVec3; 2] {
        let (i, up) = self.link_at(z);
        let p = self.pose(&self.unknowns(), 0.);
        let (at, speed) = p.point(i, up * self.links[i].axis());
        [at, speed]
    }
    /// Momentum, and that of turning about a point.
    pub fn momentum(&self, about: DVec3) -> [DVec3; 2] {
        let p = self.pose(&self.unknowns(), 0.);
        self.links
            .iter()
            .enumerate()
            .fold([DVec3::ZERO; 2], |[sum, turning], (i, l)| {
                let (at, v) = p.point(i, l.centre * l.axis());
                let own = self.inertia(i, l.turn) * l.spin;
                [
                    sum + l.mass * v,
                    turning + (at - about).cross(l.mass * v) + own,
                ]
            })
    }
    /// Energy of motion, of height and of the bent stem, J.
    pub fn energy(&self) -> [f64; 3] {
        let p = self.pose(&self.unknowns(), 0.);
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
    /// Scale branch breaking strength across every link along with wood strength.
    pub fn scale_limbs(&mut self, factor: f64) {
        for link in &mut self.links {
            link.limbs.scale_strength(factor);
        }
    }
    /// Energy of motion of the plate and the stub on it, J.
    pub fn foot_goes(&self) -> f64 {
        self.goes(&self.pose(&self.unknowns(), 0.), 0)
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

    /// The joint of the stem that has yielded most, as the height and the share
    /// of what breaks it.
    pub fn strain(&self) -> [f64; 2] {
        let used = |l: &Link| l.bent * l.spring / (YIELDS * self.tough * l.yields).max(1e-9);
        self.links[1..]
            .iter()
            .filter(|l| l.tear.is_none())
            .map(|l| [l.from, used(l)])
            .fold([0.; 2], |a, b| if b[1] > a[1] { b } else { a })
    }
    /// Part it at a height, by a saw or because it broke. This stays the lower
    /// part, and both go on just as they moved. None where it does not reach
    /// that height.
    pub fn part(&mut self, z: f64) -> Option<Self> {
        let i = if self.sawn.is_some_and(|c| (c.height - z).abs() < 1e-5) {
            self.links.iter().position(|l| (l.from - z).abs() < 1e-5)?
        } else {
            self.joint_at(z)?
        };
        self.free(i)
    }
    /// Cut at the named height in a scene set up with already severed
    /// wood. The hinge solver uses the very same tolerance.
    pub(crate) fn sever(&mut self, z: f64) -> Option<Self> {
        let i = self.insert_joint(z, 1e-5)?;
        self.free(i)
    }
    /// Put the beam joint where the saw is. A natural break can choose a
    /// neighbouring joint, but that would shift a low back cut up to 30 cm.
    pub(crate) fn saw(&mut self, section: Section) -> bool {
        if self.sawn.is_none() && self.insert_joint(section.height, 1e-5).is_none() {
            return false;
        }
        self.sawn = Some(section);
        true
    }
    pub(crate) fn remaining_cut(&self) -> Option<Section> {
        let cut = self.sawn?;
        let at = self
            .links
            .iter()
            .find(|l| (l.from - cut.height).abs() < 1e-5)?;
        let damage = at.tear.map_or(0., |t| (t.most / t.parts).min(1.));
        Some(cut.remaining(damage))
    }
    /// A small rebound can open daylight over the wedge and close it
    /// again. Withdraw for good when the crown's own weight will keep
    /// turning the hinge even if the gust dies and the tool is removed.
    pub(crate) fn tipping(&self, cut: &Section) -> bool {
        let Some(i) = self
            .links
            .iter()
            .position(|l| (l.from - cut.height).abs() < 1e-5)
        else {
            return false;
        };
        let Some(tear) = self.links[i].tear else {
            return false;
        };
        if i == 0 || (self.links[i].spin - self.links[i - 1].spin).dot(cut.axis) <= 0. {
            return false;
        }
        let bend = self.bend(i);
        if !cut.off_wedge(bend.dot(cut.axis)) {
            return false;
        }
        let damage = (tear.most / tear.parts).min(1.);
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
        let Some(cut) = self.sawn else { return 0. };
        self.links
            .iter()
            .position(|l| (l.from - cut.height).abs() < 1e-5)
            .map_or(0., |i| self.bend(i).dot(cut.axis))
    }
    /// The number of the link that begins at a height, where a new joint is made if there is
    /// none. None where it does not reach that height.
    fn joint_at(&mut self, z: f64) -> Option<usize> {
        self.insert_joint(z, 0.15)
    }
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
        let mut pieces = [(l.from, up), (z, l.long - up)].map(|(from, long)| Link {
            turn: l.turn,
            spin: l.spin,
            yields: l.yields,
            set: l.set,
            bent: l.bent,
            spared: l.spared,
            press: l.press,
            leaves: l.leaves,
            tear: l.tear,
            ..Link::new(&self.tree, from, long, l.spring)
        });
        for piece in &mut pieces {
            let widest = l.limbs.widest.max(1e-9);
            piece.limbs.shorten(|way| l.limbs.reach[way] / widest);
        }
        // The joint between them is new.
        let upper = &mut pieces[1];
        (upper.set, upper.bent, upper.spared, upper.tear) = (DVec3::ZERO, 0., DVec3::ZERO, None);
        upper.spring = spring;
        upper.yields = self.tree.breaks_at(z);
        if let Some(plate) = self.plate.as_ref().filter(|_| i == 0) {
            let (m, c, inertia) = plate.body();
            pieces[0].joined(m, c, inertia);
        }
        self.links.splice(i..=i, pieces);
        Some(i + 1)
    }
    /// Let everything from a link on go on by itself.
    fn free(&mut self, i: usize) -> Option<Self> {
        if i == 0 || i >= self.links.len() {
            return None;
        }
        self.bumps.iter_mut().for_each(|b| b.parted = true);
        self.combs.clear();
        let joint = self.pose(&self.unknowns(), 0.);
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
        self.sawn = self.sawn.filter(|c| c.height < high - 1e-5);
        top.sawn = top.sawn.filter(|c| c.height > high + 1e-5);
        self.top = Touch::default();
        self.splits[1] = 0.;
        // Each sways faster than the whole.
        self.pace();
        top.pace();
        Some(top)
    }
    /// Find the time of its slowest sway, held at its lower end.
    fn pace(&mut self) {
        let joints = [self.links[0].from].into_iter();
        let joints = joints.chain(self.links.iter().map(|l| l.from + l.long));
        let springs = [1e15].into_iter();
        let springs = springs.chain(self.links[1..].iter().map(|l| l.spring));
        let chain = Chain::with(&self.tree, joints.collect(), springs.collect());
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
    /// Break it where the wood has given way, if it has. First it only gets a joint there, that
    /// folds until its last fibres part, and then this returns the upper part. `place`, from 0
    /// to 1, says where in the stretch that the joint of the chain stands for.
    pub fn snap(&mut self, place: f64) -> Option<Self> {
        if let Some(i) = self.parted() {
            let height = self.links[i].from;
            let clean = self
                .sawn
                .is_some_and(|c| !c.split && (c.height - height).abs() < 1e-5);
            let long = if clean {
                0.
            } else {
                self.tree.splits(self.tree.diameter(height))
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
        let mid = |l: &Link| l.from + 0.5 * l.long;
        let [low, high] = [mid(&self.links[i - 1]), mid(&self.links[i])];
        let energy = self.energy()[2];
        let full = self.links.len() >= MOST;
        let at = (!full).then_some(low + place * (high - low));
        let i = at.and_then(|z| self.joint_at(z)).unwrap_or(i);
        let way = self.bend(i).normalize_or_zero();
        self.links[i].tear = Some(Tear {
            open: 0.,
            most: 0.,
            parts: self.tree.folds(),
            way,
            energy,
        });
        None
    }
    /// The strands of its roots, also once they hold no more.
    pub fn strands(&self) -> &[Strand] {
        self.plate.as_ref().map_or(&[], |p| match &p.roots {
            Some(roots) => &roots.strands,
            None => &p.grew,
        })
    }
    /// Something was pressed into its stem in the last step.
    pub fn is_touched(&self) -> bool {
        !self.bumps.is_empty()
    }
    /// Something other than another tree was pressed into its stem in the last step.
    pub fn is_held(&self) -> bool {
        self.bumps.iter().any(|b| b.guest & Guest::TREE == 0)
    }
    /// The bodywork can still be denting a stem as it comes free.
    /// Let the blow finish on the same spring, with the same dent.
    pub(crate) fn struck_by_vehicle(&self) -> bool {
        self.bumps.iter().any(|b| b.guest & Guest::WHEELS != 0)
    }
    /// The guests by their place that its stem or its limbs touch.
    pub fn touched<'a>(&'a self, guests: &'a [Guest]) -> impl Iterator<Item = usize> + 'a {
        let own = |g: &Guest| self.bumps.iter().any(|b| b.guest == g.name);
        let combed = |i: usize| self.combs.iter().any(|c| c.guest == i && c.deep > 0.);
        (0..guests.len()).filter(move |&i| own(&guests[i]) || combed(i))
    }
    /// Another tree gives an impulse to the link at a height, with its moment about the middle
    /// of that link. It takes it in its next step.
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
        let far = self
            .links
            .iter_mut()
            .flat_map(|l| l.touch.iter_mut().chain([&mut l.brush]));
        far.chain([&mut self.top]).for_each(|t| t.at -= by);
    }
    /// Whether its roots still hold it.
    pub fn is_rooted(&self) -> bool {
        self.held().is_some()
    }
    /// Whether it stands as it grew, whatever shook it.
    pub fn is_sound(&self) -> bool {
        let loose = |p: &Plate| p.roots.as_ref().map(Roots::loosened);
        let roots = self.plate.as_ref().and_then(loose);
        let whole = |l: &Link| l.tear.is_none() && l.limbs.left() > 0.999;
        roots.is_some_and(|w| w < 2e-3)
            && self.strain()[1] == 0.
            && self.lean() < 1.5e-3
            && self.links.iter().all(whole)
            && self
                .fronds
                .as_ref()
                .is_none_or(|c| !c.damaged() && !c.moving())
    }
    /// Other soil around its roots than before. They keep what they went through.
    pub fn regrow(&mut self, now: Roots) {
        if let Some(roots) = self.plate.as_mut().and_then(|p| p.roots.as_mut()) {
            roots.replace(now);
        }
    }
    /// How far the plate is from its pit over its radius. 1 or more once it has
    /// left.
    pub fn strayed(&self) -> f64 {
        let Some(plate) = &self.plate else { return 1. };
        let Some(roots) = &plate.roots else { return 1. };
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
    /// The part of the ground around its home that its plate has raised by more than `by`: the
    /// way to its side, of length 1, and how far from the home it begins against that way, m.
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
        let mut clear = |t: &mut Touch| (t.gave, t.long) = (DVec3::ZERO, 0.);
        for l in &mut self.links {
            l.touch.iter_mut().for_each(&mut clear);
            clear(&mut l.brush);
            l.wet = DVec3::ZERO;
        }
        if let Some(p) = &mut self.plate {
            p.rim.iter_mut().for_each(&mut clear);
        }
        clear(&mut self.top);
    }
    /// All contacts with the ground that gave something since `begin`.
    pub fn touches(&self) -> impl Iterator<Item = &Touch> {
        let rim = self.plate.iter().flat_map(|p| &p.rim);
        self.links
            .iter()
            .flat_map(|l| l.touch.iter().chain([&l.brush]))
            .chain([&self.top])
            .chain(rim)
            .filter(|t| t.gave != DVec3::ZERO)
    }

    /// The same, for whoever hands them on and clears them.
    pub fn touches_mut(&mut self) -> impl Iterator<Item = &mut Touch> {
        let rim = self.plate.iter_mut().flat_map(|p| &mut p.rim);
        self.links
            .iter_mut()
            .flat_map(|l| l.touch.iter_mut().chain([&mut l.brush]))
            .chain([&mut self.top])
            .chain(rim)
            .filter(|t| t.gave != DVec3::ZERO)
    }

    /// The longest step that keeps what it does within a few per cent of what it
    /// does at 1/480 s, and in a blow of what it does at 1/1920 s. The rigs
    /// `plants/sways`, `falls`, `lands` and `hit` found them, and `plants/steps`
    /// watches over them.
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
            // The petiole is short. At 10 m/s keep its travel below
            // half the depth of the stalk during a contact solve.
            (true, ..) if self.tree.kind.palm > 0. => 1. / 720.,
            (true, ..) => HIT,
            (_, true, false) => (SWAYS * self.slow).clamp(falls * MOVES, 0.05),
            (_, false, true) => falls * LANDS,
            _ => falls * MOVES,
        };
        // A splinter that whirls about turns by no more than this in a step, rad.
        let spin = self
            .links
            .iter()
            .map(|l| l.spin.length())
            .fold(0., f64::max);
        long.min((0.2 / spin).max(1. / 1920.))
    }
    /// Move on by any time, in as many steps as that takes. What lies around it
    /// stays as it is all the while, and guests go on as fast as it lets them.
    pub fn step(&mut self, dt: f64, around: &Around, guests: &mut [Guest], cables: &mut [Cable]) {
        let mut left = dt;
        while left > 1e-9 * dt {
            // Even steps, so that no short one is left over.
            let parts = (left / self.holds(!guests.is_empty()) - 1e-6)
                .ceil()
                .max(1.);
            let h = left / parts;
            self.advance(h, around, guests, cables, &mut |part, guests| {
                guests.iter_mut().for_each(|g| g.drift(part));
            });
            left -= h;
        }
    }
    /// The same in one step, no longer than it [holds](Self::holds). It leaves the
    /// guests where they are, for others to meet them, and the caller lets them
    /// [drift](Guest::drift) on.
    pub fn once(&mut self, dt: f64, around: &Around, guests: &mut [Guest], cables: &mut [Cable]) {
        self.timed(dt, around, guests, cables, |_, _, _| {});
    }
    /// As in `once`, also tell the caller which impulses arrived after
    /// the start, and how far into the step they came.
    pub(crate) fn timed(
        &mut self,
        dt: f64,
        around: &Around,
        guests: &mut [Guest],
        cables: &mut [Cable],
        mut later: impl FnMut(usize, f64, [DVec3; 2]),
    ) {
        let mut saved = Vec::new();
        let mut elapsed = 0.;
        self.advance(dt, around, guests, cables, &mut |part, guests| {
            if part == dt {
                return;
            }
            // Only a split step needs the intermediate poses. The first
            // impulse acts for the whole step, later ones for its tail.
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
        for (g, (at, turn, _)) in guests.iter_mut().zip(saved) {
            (g.at, g.turn) = (at, turn);
        }
    }
    /// Let guests move once for each accepted interval, even when a
    /// half needs splitting again.
    fn advance(
        &mut self,
        dt: f64,
        around: &Around,
        guests: &mut [Guest],
        cables: &mut [Cable],
        accepted: &mut impl FnMut(f64, &mut [Guest]),
    ) {
        if self.try_once(dt, around, guests, cables) {
            accepted(dt, guests);
        } else {
            let half = 0.5 * dt;
            self.advance(half, around, guests, cables, accepted);
            self.advance(half, around, guests, cables, accepted);
        }
    }
    /// Ask for a shorter interval before booking any impulses.
    fn try_once(
        &mut self,
        dt: f64,
        around: &Around,
        guests: &mut [Guest],
        cables: &mut [Cable],
    ) -> bool {
        if around.gravity != self.gravity {
            self.feel(around.gravity);
        }
        if self.tree.kind.palm > 0. {
            if self.fronds.is_none()
                && guests
                    .iter()
                    .any(|g| !g.is_tree() && self.nears(g.at, g.size))
            {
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
            self.masses(&p, &start, &u, dt, &mut s);
            self.springs(&p, dt, &mut s);
            self.outside(&p, dt, around, guests, cables, &mut s);
            if !s.solve() {
                break;
            }
            // Steps shorten where a contact or a root jumps back and forth.
            let size = s.b[..s.n].iter().fold(0f64, |a, b| a.max(b.abs()));
            if size > 0.7 * last {
                ease = (0.5f64 * ease).max(0.1);
            }
            last = size;
            // The forces from turning grow as spin squared. Beyond one
            // radian their change can outweigh the inertia in the solve.
            // Shorten the whole correction, then form the forces again.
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
        // A light piece can alternate between missing a tyre and pressing
        // deep into it. Booking that last trial would give the whole impulse
        // to the piece even though its motion never answered the blow.
        // Retry only loose wood. A palm crown has already advanced here.
        if !settled
            && self.plate.is_none()
            && self.fronds.is_none()
            && self.needs_shorter(&p, dt, guests, cables)
        {
            return false;
        }
        let (had, before) = (self.momentum(self.at)[0], self.books.sum());
        self.keep(&p, dt, around, guests, cables);
        self.at = p.foot[0];
        self.speed = p.speed[0];
        for (i, l) in self.links.iter_mut().enumerate() {
            (l.turn, l.spin) = (p.turn[i], p.spin[i]);
        }
        // Turning in circles is only right to the order of the step. What came
        // in from outside is exact, so the tree gets just that.
        let want = had + self.books.sum() - before;
        self.speed += (want - self.momentum(self.at)[0]) / self.goes_along();
        true
    }
    /// Does a contact spring respond faster than this step? A blow across
    /// the link moves the point of contact by translation and rotation.
    /// The spring unloads over only the part of the dent that springs back,
    /// so its fastest response has stiffness `hard / springs`.
    fn needs_shorter(&self, p: &Pose, dt: f64, guests: &[Guest], cables: &[Cable]) -> bool {
        let mobility = |i: usize, arm: DVec3| {
            let link = &self.links[i];
            let r = arm - link.centre * (p.turn[i] * DVec3::Y);
            link.mass.recip() + r.length_squared() / link.inertia[0]
        };
        // A cable can go from slack to the limit of the winch in one trial.
        // As with a blow, split a failed step while the change of pull over
        // it can reverse the speed of the end that took up the slack.
        if cables.iter().any(|c| {
            let (i, up) = self.link_at(c.on);
            let arm = p.turn[i] * (up * DVec3::Y);
            dt * (dt + CABLE_LAG) * c.stiff * mobility(i, arm) > 1.
                && (c.pull > 0. || self.pulls(p, dt, c, guests).is_some())
        }) {
            return true;
        }
        // A neighbouring stem takes its impulse on its own step. Only
        // independently moving guests can follow both halves of a blow.
        guests.iter().filter(|g| !g.is_tree()).any(|g| {
            let mut stiff = false;
            self.meets(p, dt, g, &mut |x, _, bump| {
                stiff |=
                    bump.hard * dt * dt * mobility(x.link, x.arm) > g.shapes[bump.shape].springs;
            });
            stiff
        })
    }
    /// Inertia, weight and what turning in circles asks for.
    fn masses(&self, p: &Pose, start: &[f64; SIZE], u: &[f64; SIZE], dt: f64, s: &mut System) {
        let n = self.links.len();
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
        let size = s.n;
        for r in 0..size {
            let mut sum = 0.;
            for c in 0..size {
                let m = if c <= r { s.a[r][c] } else { s.a[c][r] };
                sum += m * (u[c] - start[c]);
            }
            s.b[r] -= sum;
        }
    }
    /// The largest difference of the moments at both ends of a link, N m: a short stub that is
    /// pushed aside at its upper end splits before it breaks.
    fn shears(&self, i: usize) -> f64 {
        let l = &self.links[i];
        let area = 0.25 * PI * self.tree.diameter(l.from + 0.5 * l.long).powi(2);
        let most = SPLITS * self.tree.kind.rupture * self.tree.sound();
        self.tough * most * area / ROUND * l.long
    }
    fn springs(&self, p: &Pose, dt: f64, s: &mut System) {
        let mut above = DVec3::ZERO;
        for i in (1..self.links.len()).rev() {
            let (moment, falls, ..) = self.joint(p, dt, i, above);
            above = moment;
            s.push(3 + 3 * i, dt * moment);
            s.push(3 * i, -dt * moment);
            s.couple(i, falls);
        }
    }
    /// Moment of the joint below a link on it, how it falls with the spin of the
    /// link, times `dt`, the turn beyond what the wood bears, and whether it has split along its
    /// rings by that and not bent. `above` is the moment of the joint at its other end.
    fn joint(&self, p: &Pose, dt: f64, i: usize, above: DVec3) -> (DVec3, DMat3, DVec3, bool) {
        let l = &self.links[i];
        let turn = between(p.turn[i - 1], p.turn[i]) - p.turn[i - 1] * l.set;
        let lag = lag(self.lag, dt);
        if let Some(cut) = self
            .sawn
            .as_ref()
            .filter(|c| (c.height - l.from).abs() < 1e-5)
        {
            let damage = l.tear.map_or(0., |t| (t.most / t.parts).min(1.));
            let spin = p.spin[i] - p.spin[i - 1];
            let (moment, rate) = cut.answer(turn, spin, lag, damage, self.gravity);
            return (moment, dt * (dt + lag) * rate, DVec3::ZERO, false);
        }
        let want = l.spring * (turn + lag * (p.spin[i] - p.spin[i - 1]));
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
        // With no crown or further link to turn, a yielding joint can
        // send the light stub past straight into the opposite bend. Use
        // the secant stiffness there to let it unload in the same step.
        let falls = if i + 1 == self.links.len() && l.crown == 0. {
            falls * share * DMat3::IDENTITY
        } else {
            falls * share * (DMat3::IDENTITY - outer(way)) + 0.02 * falls * outer(way)
        };
        // The spring keeps of the turn what gives the moment, and the wood has given way by the
        // rest. Where only the speed of a swing asks for more it has not.
        let over = turn + moment / l.spring;
        let gives = over.dot(turn) > 0.;
        (moment, falls, if gives { over } else { DVec3::ZERO }, slips)
    }
    /// Note a force on its link.
    fn put(dt: f64, x: &Force, s: &mut System) {
        let load = &mut s.on[x.link];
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
    /// Hand all of them down the stem: what pushes a link pushes those below it
    /// at their upper ends.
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
    fn outside(
        &self,
        p: &Pose,
        dt: f64,
        around: &Around,
        guests: &[Guest],
        cables: &[Cable],
        s: &mut System,
    ) {
        if let Some((roots, home)) = self.held() {
            let (a, k) = roots.answer_and_slope(p.foot[0] - home, &DMat3::from_quat(p.turn[0]));
            let extra = if self.calming { lag(self.lag, dt) } else { 0. };
            let damp_f = extra * (k.moves * p.speed[0] + k.across * p.spin[0]);
            let damp_m = extra * (k.across.transpose() * p.speed[0] + k.turns * p.spin[0]);
            s.push(0, dt * (a.force - damp_f));
            s.push(3, dt * (a.moment - damp_m));
            let h = dt * (dt + extra);
            s.add(0, 0, &(h * k.moves));
            s.add(3, 0, &(h * k.across.transpose()));
            s.add(3, 3, &(h * k.turns));
        }
        self.each(p, dt, around, &mut |x, _| Self::put(dt, &x, s));
        for (i, [push, moment]) in self.given[..self.links.len()].iter().enumerate() {
            s.on[i].f += *push;
            s.on[i].moment += 0.5 * p.reach[i].cross(*push) + *moment;
        }
        for g in guests {
            self.meets(p, dt, g, &mut |x, _, _| Self::put(dt, &x, s));
        }
        for c in &self.combs {
            Self::put(dt, &self.combed(p, dt, c).0, s);
        }
        for c in cables {
            if let Some((x, ..)) = self.pulls(p, dt, c, guests) {
                Self::put(dt, &x, s);
            }
        }
        self.spread(p, s);
    }
    /// Where it wants to know the ground, and where the water and the wind.
    pub fn spots(&self) -> [Vec<DVec3>; 2] {
        let p = self.pose(&self.unknowns(), 0.);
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
            From::Wind(_) | From::Water(_) => unreachable!("no ground there"),
        }
    }
    /// The ground under a [spot](Self::spots) shows by so much more or less now what the tree
    /// has pressed into it, m. That moves nothing: a log that lies still is not thrown up by the
    /// edge of its own rut.
    pub fn lies_on(&mut self, spot: usize, rose: f64) {
        let n = self.links.len();
        let touch = match (spot.checked_sub(2 * n), &mut self.plate) {
            (None, _) => &mut self.links[spot / 2].touch[spot % 2],
            (Some(0), _) => &mut self.top,
            (Some(k), Some(plate)) => &mut plate.rim[k - 1],
            _ => return,
        };
        if touch.sunk > 0. {
            touch.sunk = (touch.sunk + rose).max(0.);
        }
    }
    fn held(&self) -> Option<(&Roots, DVec3)> {
        let plate = self.plate.as_ref()?;
        Some((plate.roots.as_ref()?, plate.home))
    }

    /// Every force of ground, water and air, with who gives it.
    fn each(&self, p: &Pose, dt: f64, around: &Around, put: &mut impl FnMut(Force, From)) {
        let n = self.links.len();
        for (i, l) in self.links.iter().enumerate() {
            let [low, mid] = [0., 0.5].map(|s| s * p.reach[i]);
            let foot = i == 0 && self.plate.is_some();
            for (k, mut arm) in [low, mid].into_iter().enumerate() {
                if k == 0 && foot {
                    continue;
                }
                if i + k == 0 {
                    arm += self.stands;
                }
                let d = self
                    .tree
                    .diameter(l.from + 0.5 * k as f64 * l.long)
                    .max(0.02);
                let size = [0.5 * l.long, d];
                let from = From::Stem(i, k);
                self.stem(p, dt, around, i, arm, 0.5 * d, size, &l.touch[k], from, put);
            }
            if i + 1 == n {
                let d = self.tree.diameter(l.from + l.long).max(0.02);
                let size = [0.25 * l.long, d];
                self.stem(
                    p,
                    dt,
                    around,
                    i,
                    p.reach[i],
                    0.5 * d,
                    size,
                    &self.top,
                    From::Top,
                    put,
                );
            }
            self.brush(p, dt, around, i, put);
            self.fluids(p, dt, around, i, put);
        }
        if let Some(plate) = self.plate.as_ref().filter(|p| p.roots.is_none()) {
            for (k, touch) in plate.rim.iter().enumerate() {
                let arm = p.turn[0] * plate.corner(k);
                let size = [0.7 * plate.radius, 0.5 * plate.depth];
                self.stem(p, dt, around, 0, arm, EDGE, size, touch, From::Rim(k), put);
            }
        }
    }
    /// A round part of a size against the ground.
    #[expect(
        clippy::too_many_arguments,
        reason = "a stem, its touch and where the force goes"
    )]
    fn stem(
        &self,
        p: &Pose,
        dt: f64,
        around: &Around,
        link: usize,
        arm: DVec3,
        radius: f64,
        size: [f64; 2],
        touch: &Touch,
        from: From,
        put: &mut impl FnMut(Force, From),
    ) {
        let (at, _) = p.point(link, arm);
        let bed = around.bed(self.spot(from));
        let deep = radius - (at - bed.at).dot(bed.normal);
        if deep <= 0. {
            return;
        }
        let area = size[0] * size[1];
        let k = SOIL * area;
        let most = area * bed.bears(deep);
        let trial = k * (deep - touch.sunk).max(0.);
        let push = trial.min(most);
        // In a dent that it does not touch nothing holds it, and the solver has to know that.
        let hard = if trial <= 0. {
            0.
        } else if trial < most {
            k
        } else {
            0.7 * most / deep.max(1e-3)
        };
        // Soil piles up in front of a log that rolls, so it pushes ahead of the
        // axis, by up to half the length of the footprint.
        let rolls = p.spin[link].cross(radius * bed.normal);
        // A stone on the way does the same.
        let ahead = (0.5 * (2. * radius * (bed.rut + deep)).sqrt())
            .max(bed.rough)
            .min(0.5 * radius);
        let arm = arm - radius * bed.normal + ahead * rolls / (rolls.length() + 0.05);
        let (_, v) = p.point(link, arm);
        let (f, falls) = rub(dt, bed.normal, push, bed.grip, k, touch.grip, v);
        let normal = outer(bed.normal);
        put(
            Force {
                link,
                arm,
                f: push * bed.normal + f,
                falls: dt * hard * normal + falls,
            },
            from,
        );
    }
    fn brush(
        &self,
        p: &Pose,
        dt: f64,
        around: &Around,
        i: usize,
        put: &mut impl FnMut(Force, From),
    ) {
        let l = &self.links[i];
        if l.limbs.count == 0. {
            return;
        }
        let mid = 0.5 * p.reach[i];
        let (at, _) = p.point(i, mid);
        let bed = around.bed(self.spot(From::Limbs(i, 0)));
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
            // The tip, up on the ground. With an arm as short as the bent limb the work of the
            // force would not be that of its spring, and a log would roll to and fro for ever.
            let arm = mid + reach * way + deep * bed.normal;
            let (_, v) = p.point(i, arm);
            // Broken limbs give no push back. The rest is a spring that loses
            // work in twigs and needles.
            let lag = lag(TWIGS, dt);
            let felt = (deep - lag * v.dot(bed.normal)).max(0.);
            let [push, hard] = l.limbs.holds(k, felt, way.cross(bed.normal).length());
            let into = -v.dot(bed.normal);
            let slow = into.abs() + SLOW;
            let (push, creaks) = (
                push * (1. + CREAKS * into / slow),
                push * CREAKS * SLOW / (slow * slow),
            );
            // What hooks in stays where it is until it is torn out. Without that memory a crown
            // would creep down every slope.
            let (f, falls) = rub(dt + lag, bed.normal, push, HOOKS, hard, l.hooks[k], v);
            let hard = if felt > 0. { (dt + lag) * hard } else { 0. };
            let hard = hard + creaks;
            put(
                Force {
                    link: i,
                    arm,
                    f: push * bed.normal + f,
                    falls: hard * outer(bed.normal) + falls,
                },
                From::Limbs(i, k),
            );
        }
    }
    fn fluids(
        &self,
        p: &Pose,
        dt: f64,
        around: &Around,
        i: usize,
        put: &mut impl FnMut(Force, From),
    ) {
        let l = &self.links[i];
        let along = p.turn[i] * DVec3::Y;
        // Wind on what is above the water, at the middle of the limbs.
        let mid = 0.5 * p.reach[i];
        let (at, v) = p.point(i, mid);
        let flow = around.water(i);
        let wide = l.limbs.widest;
        // Share of the limbs below the water.
        let half = (wide * (1. - along.y * along.y).max(0.).sqrt() + 0.5 * l.long * along.y.abs())
            .max(0.05);
        let under = flow.map_or(0., |w| (0.5 + 0.5 * (w.level - at.y) / half).clamp(0., 1.));
        let foliage = BARE_DRAG + (1. - BARE_DRAG) * l.leaves;
        let area = self.tree.crown_side(l.from, l.from + l.long) * l.limbs.left() * foliage;
        if area > 0. {
            for (share, fluid, dense, from) in [
                (1. - under, around.wind(i), AIR, From::Wind(i)),
                (
                    under,
                    flow.map_or(DVec3::ZERO, |w| w.speed),
                    WATER,
                    From::Water(i),
                ),
            ] {
                if share <= 0. {
                    continue;
                }
                let past = fluid - v;
                let size = past.length();
                let drag = 0.5 * dense * share * area * self.tree.drag(size, dense);
                let f = drag * size * past;
                put(
                    Force {
                        link: i,
                        arm: mid,
                        f,
                        falls: 1.5 * drag * size * DMat3::IDENTITY,
                    },
                    from,
                );
            }
        }
        let Some(flow) = flow else { return };
        if under > 0. && l.crown > 0. {
            // Leaves and twigs weigh about what the stem does per volume. Those that
            // broke still weigh on the stem, so they still lift it.
            let volume = l.crown / self.tree.kind.green;
            put(
                Force {
                    link: i,
                    arm: mid,
                    f: WATER * self.gravity * volume * under * DVec3::Y,
                    falls: dt * WATER * self.gravity * volume * 0.5 / half * outer(DVec3::Y),
                },
                From::Water(i),
            );
        }
        for s in [0.25, 0.75] {
            let arm = s * p.reach[i];
            let (at, v) = p.point(i, arm);
            let d = self.tree.diameter(l.from + s * l.long).max(1e-3);
            self.wet(dt, i, arm, at, v, d, 0.5 * l.long, along, flow, put);
        }
        if let Some(plate) = self.plate.as_ref().filter(|p| i == 0 && p.roots.is_none()) {
            // Water fills the pores of the plate, so only grains and wood float.
            let (_, down, _) = plate.body();
            let arm = down * along;
            let (at, v) = p.point(0, arm);
            let deep = ((flow.level - at.y) / plate.radius + 0.5).clamp(0., 1.);
            let volume = plate.soil / 2650. + plate.wood / self.tree.kind.green;
            let area = PI * plate.radius * plate.radius * deep;
            let past = flow.speed - v;
            let drag = 0.5 * WATER * area * past.length();
            put(
                Force {
                    link: 0,
                    arm,
                    f: WATER * self.gravity * volume * deep * DVec3::Y + drag * past,
                    falls: 2. * drag * DMat3::IDENTITY
                        + dt * WATER * self.gravity * volume / plate.radius * outer(DVec3::Y),
                },
                From::Water(0),
            );
        }
    }
    /// A piece of round stem in water: lift, drag and the water it takes along.
    #[expect(
        clippy::too_many_arguments,
        reason = "a stem, its touch and where the force goes"
    )]
    fn wet(
        &self,
        dt: f64,
        link: usize,
        arm: DVec3,
        at: DVec3,
        v: DVec3,
        d: f64,
        long: f64,
        along: DVec3,
        flow: Flow,
        put: &mut impl FnMut(Force, From),
    ) {
        // A leaning piece dips in over its length as well.
        let rises = 0.5 * long * along.y.abs();
        let half = 0.5 * d + rises;
        let deep = flow.level - (at.y - half);
        if deep <= 0. {
            return;
        }
        let scale = half / (0.5 * d);
        let [area, wide] = water::section(d, (deep / scale).min(d));
        let (volume, wide) = (area * long, wide * long / scale);
        let wet = (deep / (2. * half)).min(1.);
        // Speed of the water past the piece, across it and along it. Drag 0.9
        // across (Gippel 1996), a tenth of that along the bark.
        let past = flow.speed - v;
        let across = DMat3::IDENTITY - outer(along);
        let past = across * past + 0.1 * past.dot(along) * along;
        let drag = 0.5 * WATER * 0.9 * d * long * wet * past.length();
        // Water that has to move along weighs as much as what it displaces.
        let taken = WATER * volume / dt;
        put(
            Force {
                link,
                arm,
                f: WATER * self.gravity * volume * DVec3::Y + drag * past,
                falls: dt * WATER * self.gravity * wide * outer(DVec3::Y)
                    + 2. * drag * across
                    + 0.2 * drag * outer(along),
            },
            From::Water(link),
        );
        // Added mass only slows a change of speed.
        let before = self.speed_before(link, arm);
        put(
            Force {
                link,
                arm,
                f: taken * (across * (before - v)),
                falls: taken * across,
            },
            From::Water(link),
        );
    }
    /// Speed of a point at the start of the step.
    fn speed_before(&self, link: usize, arm: DVec3) -> DVec3 {
        let mut v = self.speed;
        for l in &self.links[..link] {
            v += l.spin.cross(l.long * l.axis());
        }
        v + self.links[link].spin.cross(arm)
    }

    /// Whether anything of it may come as close as `size` to a place: its stem, its limbs or
    /// its plate.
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
    /// Find the limbs that stick in a guest, and the sides of the plate once that is out of
    /// its pit.
    fn comb(&mut self, guests: &[Guest]) {
        const STUB: f64 = 0.05;
        let mut combs = std::mem::take(&mut self.combs);
        combs.clear();
        if !guests.is_empty()
            && let Some(crown) = &self.fronds
        {
            crown.touch(self, guests, &mut combs);
        }
        let mut foot = self.at;
        for (i, l) in self.links.iter().enumerate() {
            let way = l.long * l.axis();
            let mid = foot + 0.5 * way;
            let plate = self.plate.as_ref().filter(|p| {
                let out = p.roots.is_none() || self.plate_lift() > p.depth;
                i == 0 && out && p.radius > 0.
            });
            for (guest, g) in guests.iter().enumerate() {
                let near = |at: DVec3, own: f64| (at - g.at).length() < g.size + own;
                let hold = |combs: &mut Vec<Comb>, contact, start: DVec3, to: DVec3, reach: f64| {
                    let hit = |shape: &crate::around::Shape| shape.enters(g, start, to, reach);
                    let first = |a: (f64, DVec3), b: (f64, DVec3)| if b.0 < a.0 { b } else { a };
                    let Some((far, out)) = g.shapes.iter().filter_map(hit).reduce(first) else {
                        return;
                    };
                    let arm = start + far * to - foot;
                    // What comes at it from behind has no way in there.
                    let into = -to.dot(out);
                    if into <= 0. {
                        return;
                    }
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
                if l.limbs.count > 0. && near(mid, 0.5 * l.long + l.limbs.longest()) {
                    if g.is_tree() {
                        self.comb_tree(i, [foot, way], (guest, g), STUB, &mut combs);
                    } else if self.tree.kind.palm == 0. {
                        for rung in 0..RUNGS {
                            let at = foot + (rung as f64 + 0.5) / RUNGS as f64 * way;
                            if !near(at, l.limbs.longest()) {
                                continue;
                            }
                            for (k, out) in Limbs::ways().enumerate() {
                                let reach = l.limbs.at(rung, k);
                                if reach > STUB {
                                    hold(
                                        &mut combs,
                                        Contact::Limbs([rung, k]),
                                        at,
                                        l.turn * out,
                                        reach,
                                    );
                                }
                            }
                        }
                    }
                }
                if let Some(plate) = plate.filter(|p| near(foot, p.radius.max(p.depth))) {
                    let middle = foot + l.turn * dvec3(0., -0.4 * plate.depth, 0.);
                    for k in 0..RIM - 1 {
                        let corner = foot + l.turn * plate.corner(k);
                        // While still rooted, a rim corner only engages passing-body clod contact
                        // once lifted clear of the root-plate topsoil depth.
                        if plate.roots.is_some() && corner.y <= plate.home.y + plate.depth {
                            continue;
                        }
                        let to = corner - middle;
                        hold(
                            &mut combs,
                            Contact::Plate,
                            middle,
                            to.normalize_or_zero(),
                            to.length(),
                        );
                    }
                }
            }
            foot += way;
        }
        self.combs = combs;
    }
    /// Catch another tree's stem across the full branch whorl so it hangs up and breaks limbs
    /// instead of slipping between discrete rays or getting kicked sideways.
    fn comb_tree(
        &self,
        i: usize,
        [foot, way]: [DVec3; 2],
        (guest, g): (usize, &Guest),
        stub: f64,
        combs: &mut Vec<Comb>,
    ) {
        let l = &self.links[i];
        let Some(shape) = g.shapes.first() else {
            return;
        };
        let Form::Round {
            low,
            high,
            radius: bar_r,
        } = shape.form
        else {
            return;
        };
        let turn = g.turn * shape.turn;
        let a = g.at + turn * low;
        let b = g.at + turn * high;
        let seg = b - a;
        let seg_sq = seg.length_squared();
        let axis = l.axis();
        let half_rung = 0.5 * l.long / RUNGS as f64;
        let upright = axis.y > 0.5;
        for rung in 0..RUNGS {
            let rung_at = foot + (rung as f64 + 0.5) / RUNGS as f64 * way;
            let da = (a - rung_at).dot(axis);
            let db = (b - rung_at).dot(axis);
            let s = if (db - da).abs() > 1e-6 {
                (-da / (db - da)).clamp(0., 1.)
            } else {
                ((rung_at - a).dot(seg) / seg_sq.max(1e-9)).clamp(0., 1.)
            };
            let q = a + s * seg;
            let dy = (q - rung_at).dot(axis);
            if dy.abs() > half_rung + bar_r {
                continue;
            }
            let rel = (q - rung_at) - dy * axis;
            let dist = rel.length();
            let local = l.turn.conjugate() * rel;
            let sector = (local.z.atan2(local.x) / (2. * PI) * WAYS as f64).round() as i32;
            let k = sector.rem_euclid(WAYS as i32) as usize;
            let reach = l.limbs.at(rung, k);
            if reach <= stub || dist >= reach + bar_r {
                continue;
            }
            let arm = q - foot;
            let g_vel = g.speed(q);
            let (out, deep, across) = if upright {
                // Horizontal branches carry a falling stem from underneath and break if overloaded;
                // a flatter stem sweeps across more of the whorl depth than a nearly vertical one.
                let flat = (1. - (seg.y / seg_sq.sqrt().max(1e-9)).abs()).clamp(0., 1.);
                let v_deep = (bar_r + 0.5 * half_rung * flat - dy).clamp(0., half_rung);
                let cover = ((reach + bar_r - dist) / (0.5 * reach).max(0.25)).clamp(0., 1.);
                (-DVec3::Y, cover * v_deep, 1.)
            } else if (turn * DVec3::Y).y > 0.5 {
                // Branches of a falling crown sweep an upright neighbour in the fall direction
                // while moving, and hang vertically once the crown slows down.
                let v_rel = g_vel - self.speed_before(i, arm);
                let speed = v_rel.length();
                let sweep = (speed / 0.25).clamp(0., 1.);
                let cover = ((reach + bar_r - dist) / (0.5 * reach).max(0.25)).clamp(0., 1.);
                let way = (DVec3::Y + sweep * v_rel.normalize_or_zero()).normalize_or(DVec3::Y);
                let rest = (0.25 * bar_r * cover).min(0.25 * half_rung);
                let hit = (0.25 * (reach + bar_r - dist)).min(half_rung);
                (way, rest + sweep * (hit - rest), 0.5)
            } else {
                // Branches of a falling crown oppose their motion through a fallen log.
                let v_rel = g_vel - self.speed_before(i, arm);
                let speed = v_rel.length();
                if speed < 0.25 {
                    continue;
                }
                let deep = (0.25 * (reach + bar_r - dist)).min(half_rung);
                (v_rel / speed, deep, 0.5)
            };
            if deep <= 0. {
                continue;
            }
            combs.push(Comb {
                link: i,
                contact: Contact::Limbs([rung, k]),
                arm,
                out,
                deep,
                across,
                lever: dist.min(reach),
                speed: g_vel,
                guest,
            });
            if upright && dist < 0.5 * reach {
                // Near the stem, a falling tree and its crown load the adjacent whorl branches too.
                for side in [(k + WAYS - 1) % WAYS, (k + 1) % WAYS] {
                    let side_reach = l.limbs.at(rung, side);
                    if side_reach > stub && dist < side_reach + bar_r {
                        combs.push(Comb {
                            link: i,
                            contact: Contact::Limbs([rung, side]),
                            arm,
                            out,
                            deep,
                            across,
                            lever: dist.min(side_reach),
                            speed: g_vel,
                            guest,
                        });
                    }
                }
            }
        }
    }
    /// The force on limbs that a guest presses, and how deep they are in there at the end of
    /// the step.
    fn combed(&self, p: &Pose, dt: f64, c: &Comb) -> (Force, f64) {
        let (_, v) = p.point(c.link, c.arm);
        let past = v - c.speed;
        let deep = (c.deep - dt * past.dot(c.out)).max(0.);
        // Limbs damp with TWIGS; a soil clod scales with its own mass (quarter-critical) so a
        // light stump does not meet an overdamped wall on a fast grazing touch.
        let tau = if matches!(c.contact, Contact::Frond(_)) {
            0.02 + 0.016 * c.lever
        } else if matches!(c.contact, Contact::Limbs(_)) {
            TWIGS
        } else {
            0.5 * (self.mass() / CLOD[0]).sqrt()
        };
        let lag = lag(tau, dt);
        let felt = (deep - lag * past.dot(c.out)).max(0.);
        let [push, hard] = match c.contact {
            Contact::Frond(i) => self
                .fronds
                .as_ref()
                .expect("a frond contact has a crown")
                .load(i, c, felt),
            Contact::Limbs([rung, way]) if c.lever > 0. => self.links[c.link]
                .limbs
                .bears_at(rung, way, c.lever, felt, c.across),
            Contact::Limbs([rung, way]) => {
                self.links[c.link].limbs.bears(rung, way, felt, c.across)
            }
            Contact::Plate => {
                let [hard, most] = CLOD;
                if hard * felt < most {
                    [hard * felt, hard]
                } else {
                    [most, 0.]
                }
            }
        };
        let (push, creaks) = if c.lever > 0. && matches!(c.contact, Contact::Limbs(_)) {
            let into = -past.dot(c.out);
            let slow = into.abs() + SLOW;
            (
                push * (1. + CREAKS * into / slow),
                push * CREAKS * SLOW / (slow * slow),
            )
        } else {
            (push, 0.)
        };
        let grip = if c.lever > 0. {
            0.5 * HOOKS
        } else if matches!(c.contact, Contact::Plate) {
            SLIDES
        } else {
            HOOKS
        };
        let stretched = if let Contact::Frond(i) = c.contact {
            self.fronds
                .as_ref()
                .expect("a frond contact has a crown")
                .drag(i, c)
        } else {
            DVec3::ZERO
        };
        let (f, falls) = rub(dt, c.out, push, grip, hard, stretched, past);
        let hard = if felt > 0. { (dt + lag) * hard } else { 0. } + creaks;
        let force = Force {
            link: c.link,
            arm: c.arm,
            f: push * c.out + f,
            falls: hard * outer(c.out) + falls,
        };
        (force, deep)
    }

    /// The ends of the sound wood on a link, in metres from its foot.
    /// Splinters of a break give way to anything.
    pub(crate) fn sound_span(&self, i: usize) -> [f64; 2] {
        let [low, high] = self.splits.map(|s| FRAYS * s);
        let long = self.links[i].long;
        let from = if i == 0 { low.min(0.9 * long) } else { 0. };
        let to = if i + 1 == self.links.len() {
            long - high
        } else {
            long
        };
        if to - from > 0.02 {
            [from, to]
        } else {
            [from, from]
        }
    }
    fn meets(&self, p: &Pose, dt: f64, g: &Guest, put: &mut impl FnMut(Force, DVec3, Bump)) {
        /// Speed at which a stem comes out of a shape in which it should not be, m/s.
        const EASES: f64 = 0.3;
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
                    // The guest is where it was at the start of the step and the stem where it
                    // will be at the end, so that is moved back, a light one by half.
                    let own = 0.05 * (g.mass().min(self.mass()) / k).sqrt();
                    // Nothing gets deeper than it is pushed. Where the shape says so all at
                    // once, as another side of the box is the way out now, that would give
                    // work that nobody has done. What is too deep comes out at a crawl.
                    let done = old.map_or(0., |b| b.pressed * (b.hard / k).sqrt());
                    let closing = EASES - past.dot(way);
                    let pressed = deep.min(done + dt * closing).max(0.);
                    let back = own - lag(own, dt);
                    let deep = (pressed + back * v.dot(way)).max(0.);
                    // A free piece can outrun the guest. At the earlier
                    // time too, only their relative approach could have
                    // deepened the dent. Rewinding the piece alone can
                    // otherwise load a spring they have already left.
                    let deep = if self.plate.is_none() && !g.is_tree() {
                        deep.min((done + (dt - back) * closing).max(0.))
                    } else {
                        deep
                    };
                    // Metal and wood give way and stay so. They let go over a shorter way than
                    // the one that they were pressed in. Bark between two stems crushes no deeper
                    // than its own thickness; solid wood beneath it springs back.
                    let dent = old.map_or(0., |b| {
                        if b.parted {
                            deep + b.most - b.deep
                        } else {
                            b.most
                        }
                    });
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
                    let force = Force {
                        link: i,
                        arm,
                        f: push * way + f,
                        falls: hard * outer(way) + falls,
                    };
                    put(force, from, bump);
                };
            if let Form::Box { .. } = shape.form {
                // All links together have one push of one box, by the way out from where
                // they are nearest to it.
                let radius = |i: usize| {
                    0.5 * self
                        .tree
                        .diameter(self.links[i].from + 0.5 * self.links[i].long)
                };
                let ways = links.clone().map(|i| (i, shape.way_out(g, ends(i))));
                let Some((i, (far, out))) = ways.reduce(|a, b| if b.1.0 < a.1.0 { b } else { a })
                else {
                    continue;
                };
                // What is past the middle leaves by the way by which it came in. At the
                // first touch that is where it comes from, if it is fast.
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
                    shape.press(
                        g,
                        ends(i),
                        self.links[i].from + cut(i)[0],
                        radius(i),
                        (out, holds),
                        &mut sum,
                    );
                }
                let Some([deep, share, height]) = sum.mean() else {
                    continue;
                };
                let (i, up) = self.link_at(height);
                let arm = up * (p.turn[i] * DVec3::Y);
                touch(
                    i,
                    arm,
                    p.point(i, arm).0,
                    out,
                    deep,
                    share * shape.stiff,
                    holds,
                );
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
    fn pulls(&self, p: &Pose, dt: f64, c: &Cable, guests: &[Guest]) -> Option<(Force, f64, DVec3)> {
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
        let (pull, hard) = if pull > c.most {
            (c.most, 0.)
        } else {
            (pull, c.stiff * (dt + CABLE_LAG))
        };
        let side = pull / far * dt;
        let x = Force {
            link,
            arm,
            f: pull * way,
            falls: hard * outer(way) + side * (DMat3::IDENTITY - outer(way)),
        };
        Some((x, pull, end))
    }

    /// Book what was given and remember what gave way.
    fn keep(
        &mut self,
        p: &Pose,
        dt: f64,
        around: &Around,
        guests: &mut [Guest],
        cables: &mut [Cable],
    ) {
        let mut books = self.books;
        books.weight -= self.mass() * self.gravity * dt * DVec3::Y;
        let mut above = DVec3::ZERO;
        for i in (1..self.links.len()).rev() {
            let (moment, _, over, slips) = self.joint(p, dt, i, above);
            above = moment;
            let below = p.turn[i - 1].conjugate();
            let l = &mut self.links[i];
            l.set += below * over;
            // Split in two halves, a stem bends as far with half the strain in its fibres.
            if slips {
                l.spared += below * (0.5 * over);
            }
            l.bent = l.bent.max((l.set - l.spared).length());
            if l.tear.is_none()
                && let Some(cut) = self
                    .sawn
                    .as_ref()
                    .filter(|c| (c.height - l.from).abs() < 1e-5)
                && cut.yields(between(p.turn[i - 1], p.turn[i]))
            {
                l.tear = Some(Tear {
                    open: 0.,
                    most: 0.,
                    parts: cut.parts,
                    way: cut.axis,
                    energy: 0.5 * moment.length() * between(p.turn[i - 1], p.turn[i]).length(),
                });
            }
            if let Some(tear) = &mut l.tear {
                let bend = between(p.turn[i - 1], p.turn[i]);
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
        self.each(p, dt, around, &mut |x, from| {
            let (at, v) = p.point(x.link, x.arm);
            pushed[x.link] += dt * x.f;
            match from {
                From::Wind(_) => books.wind += dt * x.f,
                From::Water(_) => {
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
            self.meets(p, dt, g, &mut |x, from, bump| {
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
            let (x, deep) = self.combed(p, dt, &c);
            let g = &mut guests[c.guest];
            let j = dt * x.f;
            pushed[c.link] += j;
            books.guests += j;
            let from = p.foot[c.link] + c.arm;
            g.take([-j, -(from - g.at).cross(j)]);
            if matches!(c.contact, Contact::Frond(_)) {
                let relative = c.speed - p.point(c.link, c.arm).1;
                let turn = p.turn[c.link];
                let at = p.foot[c.link] - turn * (self.links[c.link].from * DVec3::Y);
                let bed = around.bed(self.spot(From::Limbs(c.link, 0)));
                self.fronds
                    .as_mut()
                    .expect("a frond contact has a crown")
                    .press(&c, deep, x.f, relative, dt, (at, turn, bed));
            }
            if let Contact::Limbs([rung, way]) = c.contact {
                if c.lever > 0. {
                    self.links[c.link]
                        .limbs
                        .bend_at(rung, way, c.lever, deep, c.across);
                } else {
                    self.links[c.link].limbs.bend(rung, way, deep, c.across);
                }
                aside(c.link, way, deep * c.out);
            }
        }
        for c in cables.iter_mut() {
            c.pull = 0.;
            let long = c.long - c.winds * dt;
            if let Some((x, pull, end)) = self.pulls(p, dt, c, guests) {
                c.pull = pull;
                pushed[x.link] += dt * x.f;
                books.cable += dt * x.f;
                if let Some(g) = c.guest {
                    let g = &mut guests[g];
                    let j = -dt * x.f;
                    let arm = end - g.at;
                    g.take([j, arm.cross(j)]);
                }
            }
            if c.pull < c.most {
                c.long = long.max(0.);
            }
        }
        for i in 1..self.links.len() {
            if self
                .sawn
                .is_some_and(|c| (c.height - self.links[i].from).abs() < 1e-5)
            {
                let reaction = self.dragged(p, dt, i, &pushed);
                self.load_cut(i, p.turn[i - 1] * DVec3::Y, reaction);
            } else if let Some(tear) = self.links[i].tear
                && self.dragged(p, dt, i, &pushed).length() > self.fibres(i, &tear)
            {
                self.links[i].tear = Some(Tear {
                    most: tear.parts,
                    ..tear
                });
            }
        }
        if let Some(plate) = &mut self.plate
            && let Some(roots) = &mut plate.roots
        {
            let (moved, turn) = (p.foot[0] - plate.home, DMat3::from_quat(p.turn[0]));
            let (a, k) = roots.answer_and_slope(moved, &turn);
            let extra = if self.calming { lag(self.lag, dt) } else { 0. };
            let f = a.force - extra * (k.moves * p.speed[0] + k.across * p.spin[0]);
            let m = a.moment - extra * (k.across.transpose() * p.speed[0] + k.turns * p.spin[0]);
            books.roots += dt * f;
            books.roots_moment += dt * (m + moved.cross(f));
            roots.keep(moved, &turn);
            let left = roots.strayed(moved, &turn) > LEAVES * plate.radius;
            if left || p.turn[0].mul_vec3(DVec3::Y).y < TIPS.cos() {
                plate.grew = std::mem::take(&mut roots.strands);
                plate.roots = None;
                for k in 0..RIM {
                    // It lies as deep as it is, and nothing throws it out.
                    let bed = around.bed(2 * self.links.len() + 1 + k);
                    let high = p.foot[0] + p.turn[0] * plate.corner(k) - bed.at;
                    plate.rim[k].sunk = (EDGE - high.dot(bed.normal)).max(0.);
                }
                let soil = plate.soil;
                self.weigh(soil);
            }
        }
        // What the ground remembers, contact by contact.
        for (from, at, j, v) in given {
            let bed = around.bed(self.spot(from));
            let push = j.dot(bed.normal) / dt;
            let along = match from {
                From::Stem(i, _) | From::Limbs(i, _) => p.turn[i] * DVec3::Y,
                From::Top => p.turn[self.links.len() - 1] * DVec3::Y,
                _ => DVec3::ZERO,
            };
            let touch = match from {
                From::Stem(i, k) => &mut self.links[i].touch[k],
                From::Rim(k) => &mut self.plate.as_mut().expect("a plate").rim[k],
                From::Top => &mut self.top,
                From::Limbs(i, k) => {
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
                    let wide = l.limbs.widest;
                    l.brush.size = [l.long, wide];
                    &mut l.brush
                }
                From::Wind(_) | From::Water(_) => continue,
            };
            touch.gave += j;
            touch.long += dt;
            touch.at = at;
            touch.speed = v;
            touch.along = along;
            if matches!(from, From::Limbs(..)) {
                continue;
            }
            touch.grip = -(j / dt - push * bed.normal);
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
    /// Force that the stem below a joint has on all above it in a step, N, from how that changed
    /// its speed and from what else pushed it.
    fn dragged(&self, p: &Pose, dt: f64, joint: usize, pushed: &[DVec3; MOST]) -> DVec3 {
        let all = self.links.iter().enumerate().skip(joint).map(|(k, l)| {
            let now = p.point(k, p.turn[k] * dvec3(0., l.centre, 0.)).1;
            let was = self.speed_before(k, l.centre * l.axis());
            l.mass * (now - was + dt * self.gravity * DVec3::Y) - pushed[k]
        });
        all.sum::<DVec3>() / dt
    }
    /// The most that the fibres of a break bear, N.
    fn fibres(&self, joint: usize, tear: &Tear) -> f64 {
        let area = 0.25 * PI * self.tree.diameter(self.links[joint].from).powi(2);
        let shear = SHEARS * self.tree.kind.rupture * self.tree.sound();
        self.tough * shear * area * tear.holds()
    }
    /// A transverse reaction can split the wood along the grain before
    /// the hinge yields, or tear what still holds after it starts to bend.
    pub(crate) fn load_cut(&mut self, joint: usize, normal: DVec3, reaction: DVec3) {
        let cut = self.sawn.as_mut().expect("only at the cut");
        let tear = &mut self.links[joint].tear;
        let damage = tear.map_or(0., |t| t.most / t.parts);
        if damage >= 1. {
            return;
        }
        let area = cut.area(damage);
        let capacity = self.tough * self.tree.kind.rupture * self.tree.sound() * area;
        let across = reaction.reject_from_normalized(normal).length() * ROUND;
        let held = capacity * (1. - damage);
        let crushed = reaction.dot(normal).abs() > CRUSHES * held;
        if across > SPLITS * held || crushed {
            // Pulling out the last stretched fibres parts the hinge. A
            // longitudinal split must also overload the sound wood above.
            cut.split |= across > SPLITS * capacity;
            let torn = tear.get_or_insert(Tear {
                open: 0.,
                most: 0.,
                parts: cut.parts,
                way: cut.axis,
                energy: 0.5 * reaction.length() * self.tree.diameter(cut.height) * 0.01,
            });
            torn.most = torn.parts;
        }
    }
    fn sink(&mut self, p: &Pose, around: &Around) {
        let tree = self.tree;
        let foot = self.plate.is_some();
        let settle = |touch: &mut Touch, spot: usize, at: DVec3, radius: f64, size: [f64; 2]| {
            let bed: &Bed = around.bed(spot);
            let deep = radius - (at - bed.at).dot(bed.normal);
            let area = size[0] * size[1];
            let k = SOIL * area;
            touch.size = size;
            if deep <= 0. {
                *touch = Touch {
                    gave: touch.gave,
                    long: touch.long,
                    at: touch.at,
                    size,
                    speed: touch.speed,
                    along: touch.along,
                    ..Touch::default()
                };
                return;
            }
            let most = bed.bears(deep) / SOIL;
            touch.sunk = touch.sunk.max(deep - most).min(deep);
            touch.grip /= k;
        };
        let n = self.links.len();
        for (i, l) in self.links.iter_mut().enumerate() {
            for (k, touch) in l.touch.iter_mut().enumerate() {
                if i == 0 && k == 0 && foot {
                    continue;
                }
                let d = tree.diameter(l.from + 0.5 * k as f64 * l.long).max(0.02);
                let at = p.foot[i] + 0.5 * k as f64 * p.reach[i];
                settle(touch, 2 * i + k, at, 0.5 * d, [0.5 * l.long, d]);
            }
            if i + 1 == n {
                let d = tree.diameter(l.from + l.long).max(0.02);
                settle(&mut self.top, 2 * n, p.foot[n], 0.5 * d, [0.25 * l.long, d]);
            }
        }
        if let Some(plate) = self.plate.as_mut().filter(|p| p.roots.is_none()) {
            let size = [0.7 * plate.radius, 0.5 * plate.depth];
            for k in 0..RIM {
                let at = p.foot[0] + p.turn[0] * plate.corner(k);
                settle(&mut plate.rim[k], 2 * n + 1 + k, at, EDGE, size);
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
    Wind(usize),
    Water(usize),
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
/// Damping over stiffness that a spring still needs. It pulls as it will at the
/// end of the step, and that alone damps like a lag of `dt`. Up to half a step
/// too much does not make stiff ones ring.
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
