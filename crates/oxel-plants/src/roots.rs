//! What holds a tree. A plate of soil and thick roots sits in the ground. It
//! hangs on strands, one per root that crosses its edge, and rests on pads. The
//! same sum of forces answers a cable, a truck, the wind, a pull straight up, a
//! flood and a spade.
//!
//! A root is a string in the ground: it holds along its own axis, and only in
//! tension. Lifted from the side it peels out over a growing length, hangs at a
//! slope under the soil that lies on it, and lifts with a small part of its
//! tension.
use crate::{
    math::*,
    soil::{Below, Ground},
    species::Tree,
};
use oxel_soil::Plate;

/// The numbers fitted to the tests marked "fit" in `data/expected.json`.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Law {
    /// Cross-section of all roots at the edge of the plate over that of the stem.
    pub section: f64,
    /// Length over thickness of a root beyond the plate, branches included.
    pub slender: f64,
    /// Displacement at which a strand is strongest, m.
    pub reach: f64,
    /// Further displacement in which a sliding root loses most of its grip, m.
    pub slide: f64,
    /// Roots that cannot go down go sideways: a plate is wider by its depth over the one that
    /// there is room for, to this power. At 0.5 it would keep its volume.
    pub widens: f64,
}
pub const LAW: Law = Law {
    section: 0.270,
    slender: 706.,
    reach: 0.01115,
    slide: 0.082,
    widens: 0.298,
};

/// Root wood in tension over the live stem's rupture stress.
const ROOT_WOOD: f64 = 0.6;
/// How sharply the weaker of breaking and sliding wins. Roots differ by 40 %.
const MIX: f64 = 3.;
/// How sharply the roots of a strand break at one stretch: a Weibull exponent.
/// 2.3 for roots of one thickness (Schwarz 2013). A strand holds thick and thin
/// ones, and thick ones stretch farther.
const SPREAD: f64 = 1.8;
/// Lift at which soil tears, m. Coutts 1986 saw the largest share at 5 mm of
/// lift at the edge. Pads further in lift less.
const TEAR: f64 = 0.0025;
/// A taproot is a short stiff pile. Soil holds it sideways as well as it can
/// after a push of this share of its thickness (Broms 1964).
const PILE: f64 = 0.2;
/// The part of the plate that stays stiff and bears on the lee side. Beyond it
/// roots bend. The line a plate turns about lies at 1/2 to 2/3 (Lundström 2007).
const STIFF: f64 = 0.8;
/// Unloading stiffness of soil per area, Pa/m.
pub const SOIL_PA_M: f64 = 5e7;
/// A strand that is let go recovers this share of its way (Zhang 2022).
const SPRING: f64 = 0.3;
/// What a sliding root keeps of its grip until it is out. Rough bark on soil
/// keeps rubbing. A guess: no pull of a thick root was followed to its end.
const LASTS: f64 = 0.2;
/// Roots reach this many plate radii beyond the plate, thick enough to hold.
const BEYOND: f64 = 2.;
/// Thick roots within the plate over what stands above (IPCC 2006, table 4.4:
/// all roots are 0.2 to 0.3).
const ROOT_MASS: f64 = 0.2;
const AROUND: usize = 16;
/// Pads below a plate. Frozen ground has more, along the cut through its crust.
const PADS: usize = 4 * AROUND;

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum Path {
    Side,
    Down,
    Tap,
}
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug)]
pub struct Strand {
    pub at: DVec3,
    /// Where the root goes from there.
    pub out: DVec3,
    pub path: Path,
    /// Of one root with the section of all that this stands for, m.
    pub thick: f64,
    /// Largest force along the root, N.
    pub holds: f64,
    /// Lifted by `w`, it leaves the plate at a slope of `peel √w`: it hangs like
    /// a string under the soil that lies on it.
    peel: f64,
    /// Length of the root that holds, m.
    long: f64,
    /// Share of its roots that slide out instead of breaking.
    pub slides: f64,
    /// Stretch at which it is strongest, m.
    pub reach: f64,
    /// Largest stretch and largest lift off its bed so far, m.
    pub worst: [f64; 2],
    /// Its pull at that stretch, N.
    most: f64,
}
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug)]
pub struct Pad {
    pub at: DVec3,
    pub area: f64,
    /// Whether it can carry load. Outside the stiff part it only tears.
    pub bears: bool,
    /// Tension at which the soil below tears, Pa, and the largest lift so far.
    pub tear: f64,
    pub lifted: f64,
    /// Pressed in for good, m.
    pub sunk: f64,
}
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct Roots {
    pub strands: Vec<Strand>,
    pub pads: Vec<Pad>,
    pub radius: f64,
    pub depth: f64,
    /// Mass of the plate with its roots, soil and water, and of the roots alone.
    pub mass: f64,
    pub wood: f64,
    pub volume: f64,
    /// How strongly the place pulls down, m/s².
    pub gravity: f64,
    /// Lift of the ground water on it, N.
    pub floats: f64,
    /// Pressure at rest on the pads, Pa.
    pub rest: f64,
    bearing: Plate,
    /// Sinkage that belongs to the pressure at rest.
    first: f64,
    side: f64,
    law: Law,
}
/// What the ground does to the tree at the base of the stem.
#[derive(Clone, Copy, Default, Debug)]
pub struct Answer {
    pub force: DVec3,
    pub moment: DVec3,
    /// Moment about the line it turns on: strands sideways, down, taproot, torn soil.
    pub by: [f64; 4],
    /// Distance of that line from the stem.
    pub hinge: f64,
}
/// How much force and moment fall per move and turn, in blocks. The missing one
/// is the transpose of `across`.
#[derive(Clone, Copy, Debug)]
pub struct Stiffness {
    pub moves: DMat3,
    pub across: DMat3,
    pub turns: DMat3,
}
impl Stiffness {
    /// Not derived: the default matrix is the identity.
    pub const NONE: Self = Self {
        moves: DMat3::ZERO,
        across: DMat3::ZERO,
        turns: DMat3::ZERO,
    };
    fn add(&mut self, arm: DVec3, k: DMat3) {
        let x = crossing(arm);
        let kx = k * x;
        self.moves += k;
        self.across -= kx;
        self.turns -= x * kx;
    }
    pub fn matrix(&self) -> [[f64; 6]; 6] {
        std::array::from_fn(|r| {
            std::array::from_fn(|c| match (r < 3, c < 3) {
                (true, true) => self.moves.col(c)[r],
                (true, false) => self.across.col(c - 3)[r],
                (false, true) => self.across.col(r - 3)[c],
                (false, false) => self.turns.col(c - 3)[r - 3],
            })
        })
    }
}

/// Rise along the square root while friction spreads along the roots, then
/// roots break one after another, while
/// others slide out. Gives the share of the largest force and its slope.
fn strand_curve(x: f64, slides: f64, slide: f64) -> [f64; 2] {
    if x < 0.01 {
        // Straight here, so that the first push has a finite stiffness.
        return [10. * x, 10.];
    }
    let root = x.sqrt();
    if x < 1. {
        return [root, 0.5 / root];
    }
    let power = x.powf(SPREAD);
    let whole = root * ((1. - power) / (2. * SPREAD)).exp();
    let left = (1. - LASTS) * (-(x - 1.) / slide).exp();
    [
        (1. - slides) * whole + slides * (LASTS + left),
        (1. - slides) * whole * (0.5 - 0.5 * power) / x - slides * left / slide,
    ]
}
impl Strand {
    /// Share of it that has parted: the roots that broke, as those that slide only come out.
    pub fn torn(&self) -> f64 {
        let x = self.worst[0] / self.reach;
        if x <= 1. {
            return 0.;
        }
        1. - ((1. - x.powf(SPREAD)) / (2. * SPREAD)).exp()
    }
    fn curve(&self, u: f64, law: &Law) -> [f64; 2] {
        let [f, slope] = strand_curve(u / self.reach, self.slides, law.slide / law.reach);
        [self.holds * f, self.holds * slope / self.reach]
    }
    /// Tension at a stretch, and its slope.
    fn pull(&self, stretch: f64, law: &Law) -> [f64; 2] {
        // It was once loaded to its worst and let go.
        let worst = self.worst[0];
        if stretch >= worst {
            return self.curve(stretch, law);
        }
        let way = SPRING * worst;
        let left = 1. - (worst - stretch) / way;
        if left > 0. {
            [self.most * left, self.most / way]
        } else {
            [0.; 2]
        }
    }
    /// How steeply a root leaves the plate that lifted off it by `w`.
    fn steep(&self, w: f64) -> f64 {
        let near = 0.01 * self.reach;
        self.peel * w / w.max(near).sqrt()
    }
    /// What pulls on the root: its end moved away along it by `along`, and rose
    /// off its bed by `w`. A string under a load is a third longer than its
    /// chord, times the square of its slope.
    fn stretch(&self, along: f64, w: f64) -> f64 {
        (along + self.steep(w) * w / 3.).max(0.)
    }
    /// Share of the root that still lies in the ground.
    fn beds(&self, w: f64) -> f64 {
        let free = 2. * w.max(self.worst[1]).sqrt() / self.peel;
        (1. - free / self.long).max(0.)
    }
    /// Force on the plate when its end of the root moved by `u`, and how that
    /// falls with a further move.
    fn answer(&self, u: DVec3, law: &Law) -> (DVec3, DMat3) {
        if self.path == Path::Tap {
            // A pile holds every way alike. Along the way the slope counts, and
            // across it the turning force.
            let size = u.length().max(1e-12);
            let way = u / size;
            let [f, slope] = self.pull(size, law);
            let k = outer(way);
            let k = k * slope.max(0.) + (DMat3::IDENTITY - k) * (f / size);
            return (-way * f, k);
        }
        let along = -u.dot(self.out);
        let across = u + along * self.out;
        let w = across.length();
        let [f, slope] = self.pull(self.stretch(along, w), law);
        if f <= 0. {
            return (DVec3::ZERO, DMat3::ZERO);
        }
        let beds = self.beds(w);
        let (f, slope) = (f * beds, slope.max(0.) * beds);
        if w < 1e-12 {
            let axis = outer(self.out);
            let side = f * self.steep(1e-6) / 1e-6;
            return (f * self.out, axis * slope + (DMat3::IDENTITY - axis) * side);
        }
        let off = across / w;
        let steep = self.steep(w);
        let long = (1. + steep * steep).sqrt();
        let way = (self.out - steep * off) / long;
        let grows = self.out - 0.5 * steep * off;
        let turns = (off + steep * self.out) * (0.5 * steep / w / long.powi(3));
        let k = columns(way * slope, grows) + columns(turns * f, off);
        let round = DMat3::IDENTITY - outer(off) - outer(self.out);
        let k = 0.5 * (k + k.transpose()) + round * (f * steep / (long * w));
        (f * way, k)
    }
}

impl Roots {
    /// Roots grown in `home` that stand in the soil `now`, which may differ from
    /// place to place around the stem. The first gives the shape, the second the
    /// strength, so a flood, a spade or frost needs no new tree.
    pub fn grow(tree: &Tree, home: &Ground, now: impl Fn(DVec3) -> Below, law: &Law) -> Self {
        let d = tree.dbh;
        // Plate size, between Swiss winching tests and 2500 wind-thrown trees.
        let (wide, deep) = (2.65 * d.powf(0.77), 1.6 * d.powf(0.75));
        let depth = deep.min(home.rootable.max(0.1)).min(home.table().max(0.15));
        let radius = wide * (deep / depth).powf(law.widens);
        let volume = 0.5 * PI * radius * radius * depth;
        let below = now(DVec3::ZERO);
        let ground = below.ground;
        let steps = 20;
        let soil: f64 = (0..steps)
            .map(|i| (i as f64 + 0.5) / steps as f64)
            .map(|s| volume * 2. * (1. - s) / steps as f64 * below.at(s * depth).density)
            .sum();
        let wood = ROOT_MASS * tree.mass();
        let mass = soil + wood;
        let under = (1. - ground.table().max(0.) / depth).clamp(0., 1.);
        let gravity = ground.gravity;
        let floats = WATER * gravity * volume * under * under;
        let strong = ROOT_WOOD * tree.kind.rupture;
        // Rot takes the thin ends first, so both ways to fail lose alike.
        let section = law.section * PI / 4. * d * d * tree.sound();
        let mut strands = vec![];
        let mut hang = |at: DVec3, out: DVec3, share: f64, path: Path| {
            // The strength of the soil along the root beyond the plate.
            let place = now(at + 0.5 * BEYOND * radius * out);
            let deep = match path {
                Path::Tap => -at.y + 0.3 * depth,
                _ => -at.y - 0.25 * BEYOND * radius * out.y,
            };
            let s = place.at(deep.min(place.ground.rootable));
            let grip = s.cohesion + 0.75 * s.stress * s.friction;
            let slip = (4. * grip * law.slender).max(1.);
            let mean = (strong.powf(-MIX) + slip.powf(-MIX)).powf(-1. / MIX);
            let holds = share * section * mean;
            // Its branches lift the soil between it and its neighbours, which
            // hangs on by its own strength on both sides.
            let from = (-at.y - place.ground.gone).max(0.);
            let wide = 2. * PI * (1. + 0.5 * BEYOND) * radius / AROUND as f64;
            let near = place.at(-at.y);
            let lies = (2. * near.cohesion + near.stress * near.friction) * from
                + near.density * gravity * wide * from.min(0.3 * depth);
            strands.push(Strand {
                at,
                out,
                path,
                thick: (4. * share * section / PI).sqrt(),
                holds,
                peel: (2. * lies.max(1.) / holds).sqrt(),
                long: BEYOND * radius,
                slides: (mean / slip).powf(MIX),
                reach: if path == Path::Tap {
                    PILE * (4. * share * law.section / PI).sqrt() * d
                } else {
                    law.reach
                },
                worst: [0.; 2],
                most: 0.,
            });
        };
        let around = |k: usize| {
            let (s, c) = (2. * PI * (k as f64 + 0.5) / AROUND as f64).sin_cos();
            dvec3(c, 0., s)
        };
        // Roots that meet rock or the water table turn sideways: spruces on wet
        // ground put more into their roots, and wider (Nicoll and Ray 1996).
        let room = |end: f64| ((end - depth) / (0.3 * depth)).clamp(0., 1.);
        let fits = room(home.rootable.min(home.table()));
        let [side, down, tap] = tree.kind.roots;
        let side = side + (1. - fits) * (down + tap);
        let (down, tap) = (down * fits, tap * fits);
        for way in (0..AROUND).map(around) {
            for (level, dips) in [(0.15, 0.), (0.45, 20f64), (0.75, 40.)] {
                // Low ones leave the plate obliquely where there is room.
                let (sin, cos) = (fits * dips.to_radians()).sin_cos();
                let r = radius * (1. - level * level);
                let at = r * way - level * depth * DVec3::Y;
                let out = cos * way - sin * DVec3::Y;
                hang(at, out, side / (3 * AROUND) as f64, Path::Side);
            }
            if down > 0. {
                let at = 0.55 * radius * way - 0.7 * depth * DVec3::Y;
                hang(at, -DVec3::Y, down / AROUND as f64, Path::Down);
            }
        }
        if tap > 0. {
            for deep in [1., 1.6] {
                hang(-deep * depth * DVec3::Y, -DVec3::Y, 0.5 * tap, Path::Tap);
            }
        }
        let mut pads = vec![];
        for (i, r) in [0.18, 0.41, 0.67, 0.90].into_iter().enumerate() {
            let edges = [0., 0.28, 0.53, STIFF, 1.];
            let area = PI * radius * radius * (edges[i + 1] * edges[i + 1] - edges[i] * edges[i]);
            for way in (0..AROUND).map(around) {
                let at = r * radius * way - depth * (1. - r * r) * DVec3::Y;
                let here = now(at);
                let under = here.at(depth.min(here.ground.rootable)).cohesion;
                pads.push(Pad {
                    at,
                    area: area / AROUND as f64,
                    bears: r < STIFF && here.ground.gone < depth,
                    tear: under.min(here.at(-at.y).cohesion),
                    lifted: 0.,
                    sunk: 0.,
                });
            }
        }
        if ground.frost() > 0. {
            // A frozen crust holds along its cut, all round.
            let thick = ground.frost().min(depth);
            for way in (0..AROUND).map(around) {
                let at = radius * way - 0.5 * thick * DVec3::Y;
                pads.push(Pad {
                    at,
                    area: 2. * PI * radius * thick / AROUND as f64,
                    bears: false,
                    tear: now(at).at(ground.gone + 0.5 * thick).cohesion,
                    lifted: 0.,
                    sunk: 0.,
                });
            }
        }
        let carried: f64 = pads.iter().filter(|p| p.bears).map(|p| p.area).sum();
        // What soil beside the plate resists before it is pushed out (Rankine).
        let mid = below.at(0.5 * depth);
        let sine = mid.friction / (1. + mid.friction * mid.friction).sqrt();
        let passive = (1. + sine) / (1. - sine);
        let side = (passive * mid.stress + 2. * mid.cohesion.min(50e3) * passive.sqrt())
            * depth
            * 2.
            * radius;
        let rest = ((mass + tree.mass()) * gravity - floats) / carried.max(0.01 * radius * radius);
        let bearing = ground.bearing(radius);
        Self {
            strands,
            pads,
            radius,
            depth,
            mass,
            wood,
            volume,
            gravity,
            floats,
            rest,
            first: bearing.depth(rest),
            bearing,
            side,
            law: *law,
        }
    }
    /// A trench along a line, deeper than the plate. What lies farther than
    /// `far` in the direction `way` is cut off.
    pub fn cut(&mut self, way: DVec3, far: f64) {
        self.strands.retain(|s| s.at.dot(way) < far);
        self.pads.retain(|p| p.at.dot(way) < far);
    }
    /// Largest force that lifts the plate straight up, without a tree on it, N.
    pub fn lifts(&self) -> f64 {
        (1..400)
            .map(|i| self.radius * (i as f64 / 400.).powi(2))
            .map(|up| {
                let held = self.answer(up * DVec3::Y, &DMat3::IDENTITY).force.y;
                self.mass * self.gravity - self.floats - held
            })
            .fold(0., f64::max)
    }
    /// Pressure under a pad that moved down by `s`, and how far it wanted to be
    /// beyond what the soil bears.
    fn bears(&self, pad: &Pad, s: f64) -> [f64; 2] {
        let trial = self.rest + SOIL_PA_M * (s - pad.sunk);
        if trial <= self.rest {
            return [trial.max(0.), trial - self.rest];
        }
        let most = self.bearing.pressure(self.first + s).max(self.rest);
        [trial.min(most), trial - most]
    }
    /// Upward force on a pad that rose by `up`, its slope, and the part that is
    /// torn soil.
    fn pad(&self, p: &Pad, up: f64) -> [f64; 3] {
        let (mut f, mut slope, mut torn) = (0., 0., 0.);
        if p.bears {
            let [now, over] = self.bears(p, -up);
            f += p.area * now;
            slope += p.area
                * if over < 0. && now > 0. {
                    SOIL_PA_M
                } else {
                    self.bearing.power * now / (self.first - up).max(1e-3)
                };
        }
        if up > 0. {
            let x = up / TEAR;
            let (t, steep) = if up < p.lifted {
                let t = (1. - p.lifted / TEAR).exp();
                (t * x, t)
            } else {
                let t = (1. - x).exp();
                (t * x, t * (1. - x).max(0.))
            };
            torn = -p.tear * p.area * t;
            slope += p.tear * p.area * steep / TEAR;
        }
        [f + torn, slope, torn]
    }
    /// Soil beside the plate, as long as the plate is still in its pit: the
    /// point at half depth where it pushes, its force and the slope.
    fn beside(&self, moved: DVec3, turn: &DMat3) -> (DVec3, DVec3, DMat3) {
        let arm = *turn * dvec3(0., -0.5 * self.depth, 0.);
        let flat = dvec3(moved.x + arm.x, 0., moved.z + arm.z);
        let (far, edge) = (flat.length(), 0.02 * self.depth);
        let most = (1. - moved.y.max(0.) / self.depth).max(0.) * self.side;
        let force = -flat * (most / far.max(edge));
        let k = if far < edge { most / edge } else { 0. };
        (arm, force, DMat3::from_diagonal(dvec3(k, 0., k)))
    }
    /// Force and moment of the ground on a plate that moved and turned.
    pub fn answer(&self, moved: DVec3, turn: &DMat3) -> Answer {
        self.sum(moved, turn, None)
    }
    /// The same with how much they fall per move and turn. The slope only
    /// steers Newton steps, so it leaves out how the arms change.
    pub fn answer_and_slope(&self, moved: DVec3, turn: &DMat3) -> (Answer, Stiffness) {
        let mut k = Stiffness::NONE;
        let answer = self.sum(moved, turn, Some(&mut k));
        (answer, k)
    }
    fn sum(&self, moved: DVec3, turn: &DMat3, mut slope: Option<&mut Stiffness>) -> Answer {
        let mut a = Answer::default();
        let mut push = |arm: DVec3, f: DVec3, k: DMat3| {
            a.force += f;
            a.moment += arm.cross(f);
            if let Some(slope) = &mut slope {
                slope.add(arm, k);
            }
        };
        let mut by = [(0., 0.); 4];
        for s in &self.strands {
            let arm = *turn * s.at;
            let (f, k) = s.answer(moved + arm - s.at, &self.law);
            push(arm, f, k);
            let by = &mut by[s.path as usize];
            *by = (by.0 + arm.cross(f).z, by.1 + f.y);
        }
        let (mut carried, mut there) = (0., 0.);
        for p in &self.pads {
            let arm = *turn * p.at;
            let [f, k, torn] = self.pad(p, moved.y + arm.y - p.at.y);
            push(arm, f * DVec3::Y, DMat3::from_diagonal(dvec3(0., k, 0.)));
            carried += f - torn;
            there += (f - torn) * arm.x;
            by[3] = (by[3].0 + torn * arm.x, by[3].1 + torn);
        }
        let (arm, f, k) = self.beside(moved, turn);
        push(arm, f, k);
        if carried > 0. {
            a.hinge = there / carried;
        }
        // About the hinge instead of the stem.
        a.by = by.map(|(moment, up)| moment - a.hinge * up);
        a
    }
    /// How far the plate is from its pit: the smallest way of any part of its
    /// lower side, m.
    pub fn strayed(&self, moved: DVec3, turn: &DMat3) -> f64 {
        let way = |p: &Pad| (moved + *turn * p.at - p.at).length();
        self.pads.iter().map(way).fold(f64::INFINITY, f64::min)
    }
    /// How far any part of the soil under it was torn off so far, m.
    pub fn loosened(&self) -> f64 {
        self.pads.iter().map(|p| p.lifted).fold(0., f64::max)
    }
    /// Shares of what all of them could hold that have slid out of the soil and
    /// that have broken: those that were stretched beyond where they are
    /// strongest.
    pub fn gave(&self) -> [f64; 2] {
        let all: f64 = self.strands.iter().map(|s| s.holds).sum();
        let past = self.strands.iter().filter(|s| s.worst[0] > s.reach);
        let sum = past.fold([0.; 2], |[slid, broke], s| {
            [slid + s.holds * s.slides, broke + s.holds * (1. - s.slides)]
        });
        sum.map(|v| v / all.max(1e-9))
    }
    /// Something else pulls at it from now on, m/s². What the soil then holds takes roots that
    /// [grow](Self::grow) in it, and [`replace`](Self::replace).
    pub(crate) fn feel(&mut self, gravity: f64) {
        let more = gravity / self.gravity;
        self.gravity = gravity;
        self.floats *= more;
        self.rest *= more;
        self.first = self.bearing.depth(self.rest);
    }
    /// The same roots in other soil. They keep the worst that happened.
    pub(crate) fn replace(&mut self, mut now: Self) {
        for (new, old) in now.strands.iter_mut().zip(&self.strands) {
            new.worst = old.worst;
            new.most = new.curve(new.worst[0], &now.law)[0];
        }
        for (new, old) in now.pads.iter_mut().zip(&self.pads) {
            (new.lifted, new.sunk) = (old.lifted, old.sunk);
        }
        *self = now;
    }
    /// Remember the worst that happened, so that a rocked tree stays loose.
    pub fn keep(&mut self, moved: DVec3, turn: &DMat3) {
        for s in &mut self.strands {
            let u = moved + *turn * s.at - s.at;
            let (stretch, off) = if s.path == Path::Tap {
                (u.length(), 0.)
            } else {
                let along = -u.dot(s.out);
                let off = (u + along * s.out).length();
                (s.stretch(along, off), off)
            };
            if stretch > s.worst[0] {
                s.most = s.curve(stretch, &self.law)[0];
            }
            s.worst = [s.worst[0].max(stretch), s.worst[1].max(off)];
        }
        for i in 0..self.pads.len() {
            let p = self.pads[i];
            let up = moved.y + (*turn * p.at).y - p.at.y;
            self.pads[i].lifted = p.lifted.max(up);
            if p.bears {
                let over = self.bears(&p, -up)[1];
                if over > 0. {
                    self.pads[i].sunk += over / SOIL_PA_M;
                }
            }
        }
    }
}

/// One moment of a slow pull.
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    pub angle: f64,
    /// Of the ground at the base of the stem, N m.
    pub holds: f64,
    /// Of the leaning tree's own weight.
    pub leans: f64,
    /// Lift of the far edge of the plate.
    pub lift: f64,
    pub moved: DVec3,
    pub answer: Answer,
    /// Of the plate's weight about the line it turns on.
    pub plate: f64,
    /// How strongly the place pulls down, m/s².
    pub gravity: f64,
}

/// A tree that a rope at a height pulls over towards +X, so slowly that the plate
/// settles where all forces balance.
struct Pull {
    /// Weight of the tree and of its plate in the water, N.
    weight: f64,
    plate: f64,
    /// Height of its centre and of the rope, m.
    centre: f64,
    rope: f64,
    /// How far the plate has moved sideways and up, m.
    at: [f64; 2],
}
impl Pull {
    fn new(tree: &Tree, roots: &Roots, rope: f64) -> Self {
        Self {
            weight: tree.mass() * roots.gravity,
            plate: roots.mass * roots.gravity - roots.floats,
            centre: tree.centre(),
            rope,
            at: [0.; 2],
        }
    }
    /// Let it lean by an angle and find its balance, but for this share of the weight.
    fn lean(&mut self, roots: &Roots, angle: f64, close: f64) -> Moment {
        let Self {
            weight,
            plate,
            centre,
            rope,
            at,
        } = self;
        let (weight, plate, rope) = (*weight, *plate, *rope);
        let leans = weight * *centre * angle.sin();
        let turn = lean(angle);
        // Leaning towards +X turns about -Z, so what holds is positive about Z.
        // Soil and roots stiffen at once where they were loaded before, so the
        // steps shorten each time they jump over the place of rest.
        let mut last = [0.; 2];
        let mut soft = weight + plate;
        for _ in 0..300 {
            let (a, k) = roots.answer_and_slope(dvec3(at[0], at[1], 0.), &turn);
            let holds = a.moment.z + plate * roots.depth / 3. * angle.sin();
            let winch = (holds - leans) / rope;
            let off = [a.force.x + winch, a.force.y - weight - plate];
            if off[0].abs().max(off[1].abs()) < close * (weight + plate) {
                break;
            }
            let k = k.matrix();
            let over = off[0] * last[0] + off[1] * last[1] < 0.;
            soft = if over {
                4. * soft
            } else {
                (0.7 * soft).max(weight + plate)
            };
            last = off;
            let j = [
                k[0][0] + k[5][0] / rope + soft,
                k[0][1] + k[5][1] / rope,
                k[1][0],
                k[1][1] + soft,
            ];
            let det = j[0] * j[3] - j[1] * j[2];
            let step = [
                (j[3] * off[0] - j[1] * off[1]) / det,
                (j[0] * off[1] - j[2] * off[0]) / det,
            ];
            let far = step[0].hypot(step[1]);
            let share = (0.02 / far).min(1.);
            *at = [at[0] + share * step[0], at[1] + share * step[1]];
        }
        let moved = dvec3(at[0], at[1], 0.);
        let answer = roots.answer(moved, &turn);
        Moment {
            angle,
            holds: answer.moment.z + plate * roots.depth / 3. * angle.sin(),
            leans,
            lift: at[1] + roots.radius * angle.sin(),
            moved,
            answer,
            plate: plate * answer.hinge,
            gravity: roots.gravity,
        }
    }
}

/// Pull a tree over towards +X, slowly, by a rope at a height.
pub fn pull_over(tree: &Tree, roots: &mut Roots, rope: f64, until: f64) -> Vec<Moment> {
    let mut pull = Pull::new(tree, roots, rope);
    let mut out = vec![];
    let mut angle: f64 = 0.;
    while angle < until {
        angle += (0.04 * angle).clamp(2e-5, 0.5f64.to_radians());
        let moment = pull.lean(roots, angle, 1e-5);
        roots.keep(moment.moved, &lean(angle));
        out.push(moment);
    }
    out
}
/// The moment of that pull at which the rope is tightest, in a hundredth of the time.
///
/// A pull that never lets go loads each root and pad only once, so any lean can be
/// solved by itself. Soil that is the same all round makes both halves of the plate
/// alike, and one is enough.
///
/// Frozen ground remembers the way on which its crust broke, so there this may find up to half
/// less than a slow pull does.
pub fn tightest(tree: &Tree, mut roots: Roots, rope: f64) -> Moment {
    const WIDER: f64 = 1.35;
    roots.strands.retain(|s| s.at.z >= 0.);
    roots.pads.retain(|p| p.at.z >= 0.);
    let beside = roots.strands.iter_mut().filter(|s| s.at.z > 0.);
    beside.for_each(|s| s.holds *= 2.);
    roots.pads.iter_mut().for_each(|p| p.area *= 2.);
    let frozen = roots.pads.len() > PADS / 2;
    let mut pull = Pull::new(tree, &roots, rope);
    let tight = |m: &Moment| m.holds - m.leans;
    // Steps of a third up to the top and a fifth past it: thin trees lean on the soil below
    // them once more after their first roots have given way. Frozen ground has two tops, its
    // crust and then its roots. Then the top of a parabola through the best and its neighbours.
    const STEPS: usize = 15;
    let mut all = [None; STEPS];
    let mut most = 0f64;
    for (i, one) in all.iter_mut().enumerate() {
        let m = pull.lean(&roots, 0.01 * WIDER.powi(i as i32), 1e-3);
        *one = Some((m, pull.at));
        if !frozen && tight(&m) < 0.8 * most {
            break;
        }
        most = most.max(tight(&m));
    }
    let of = |i: usize| all.get(i).copied().flatten();
    let first = |a: usize, b: usize| {
        let far = |i| of(i).map_or(f64::NEG_INFINITY, |(m, _)| tight(&m));
        if far(b) > far(a) { b } else { a }
    };
    let best = (0..STEPS).fold(0, first);
    let mid = of(best).expect("it was solved");
    let (Some(low), Some(high)) = (best.checked_sub(1).and_then(of), of(best + 1)) else {
        return mid.0;
    };
    // Some tops are narrower than a step, so look half a step to both sides too.
    let half = WIDER.sqrt();
    let [left, right] = [half.recip(), half].map(|by| {
        pull.at = mid.1;
        let m = pull.lean(&roots, mid.0.angle * by, 1e-3);
        (m, pull.at)
    });
    let row = [low, left, mid, right, high];
    let top = (1..4).fold(1, |a, b| {
        if tight(&row[b].0) > tight(&row[a].0) {
            b
        } else {
            a
        }
    });
    let [a, b, c] = [top - 1, top, top + 1].map(|i| tight(&row[i].0));
    let (top, at) = row[top];
    let bends = a - 2. * b + c;
    let off = if bends < 0. {
        0.5 * (a - c) / bends
    } else {
        0.
    };
    pull.at = at;
    let peak = pull.lean(&roots, top.angle * half.powf(off.clamp(-1., 1.)), 1e-3);
    if tight(&peak) > tight(&top) {
        peak
    } else {
        top
    }
}
/// Rotation at which a curve first reaches a share of its maximum.
pub fn reaches(curve: &[Moment], share: f64) -> f64 {
    let want = share * strongest(curve).holds;
    let i = curve.iter().position(|m| m.holds >= want).unwrap_or(0);
    let (a, b) = if i == 0 {
        (0., 0.)
    } else {
        (curve[i - 1].angle, curve[i - 1].holds)
    };
    a + (curve[i].angle - a) * (want - b) / (curve[i].holds - b)
}
/// The moment at which the ground holds the most.
pub fn strongest(curve: &[Moment]) -> &Moment {
    curve
        .iter()
        .max_by(|a, b| a.holds.total_cmp(&b.holds))
        .expect("a curve")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::species::*;

    fn loam() -> Ground {
        Ground::new([0.1, 0.35, 0.55, 0.], 1.2, 0.3)
    }
    fn spruce() -> Roots {
        let g = loam();
        Roots::grow(&Tree::new(&SPRUCE, 0.3, 25.4), &g, |_| g.strata(), &LAW)
    }

    /// The slope that steers the solver is that of the force.
    #[test]
    fn slope_matches_force() {
        let r = spruce();
        let at = |x: [f64; 6]| {
            let [moved, turned] = halves(&x);
            r.answer_and_slope(moved, &DMat3::from_quat(DQuat::from_scaled_axis(turned)))
        };
        let x = [2e-3, -1e-4, 1e-3, 1e-3, 5e-4, -2e-3];
        let k = at(x).1.matrix();
        let most = (0..6).map(|i| k[i][i]).fold(0., f64::max);
        for c in 0..6 {
            let e = 1e-7;
            let (mut low, mut high) = (x, x);
            low[c] -= e;
            high[c] += e;
            let of = |x| {
                let a = at(x).0;
                six(a.force, a.moment)
            };
            let (low, high) = (of(low), of(high));
            for row in 0..6 {
                let want = -(high[row] - low[row]) / (2. * e);
                assert!(
                    (want - k[row][c]).abs() < 0.02 * most,
                    "{row} {c}: {want:.0} {:.0}",
                    k[row][c]
                );
            }
        }
    }

    /// Lifted straight up, a root at the side peels out and does not pull with
    /// its full strength.
    #[test]
    fn a_root_holds_along_its_own_axis_and_only_in_tension() {
        let r = spruce();
        let s = r.strands.iter().find(|s| s.path == Path::Side).unwrap();
        let at = |u| s.answer(u, &r.law).0;
        let along = at(-s.reach * s.out);
        assert!((along - s.holds * s.out).length() < 1e-6 * s.holds);
        assert_eq!(at(s.reach * s.out).length(), 0.);
        let up = at(s.reach * DVec3::Y);
        assert!(up.y < 0. && up.length() <= s.holds);
        assert!(-up.y < 0.6 * s.holds, "{} of {}", -up.y, s.holds);
    }

    #[test]
    fn a_rocked_plate_stays_loose() {
        let mut r = spruce();
        let push = |r: &Roots, a: f64| r.answer(DVec3::ZERO, &lean(a)).moment.z;
        let (little, much) = (0.01, 0.05);
        let fresh = push(&r, little);
        r.keep(DVec3::ZERO, &lean(much));
        assert!(push(&r, little) < 0.5 * fresh);
        assert!(push(&r, much) > fresh);
    }
}
