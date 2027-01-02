//! Somebody in deep water: limbs move like those of measured swimmers, and the water pushes each
//! piece. Metres from the middle between the hips: X to the left, Y up the spine, Z out of the
//! chest.
use crate::{
    person::*,
    pose::{bend, midway},
    skeleton::{Joint, PERSON},
    water,
};
use oxel_ground::Ground;
use oxel_hydro::{Entry, Form};
use oxel_systems::math::*;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

/// Upper arm, forearm, thigh and shin of [`PERSON`], m.
const ARM: [f64; 2] = [0.2517, 0.2576];
const LEG: [f64; 2] = [0.4220, 0.4466];
const COLLAR: f64 = 0.174;
/// Inertia about the hips, kg m², stretched and with the knees at the chest, water included.
const INERTIA: [f64; 2] = [20., 9.];
/// How much more water holds a limb at the start of its way than a steady flow: hands, feet,
/// forearms and shins (Keulegan and Carpenter 1958). Hands fitted to table 5 of Schnitzler et al.
/// 2021.
const FRESH: [f64; 3] = [1.5 * 2., 2.56, 1.45];
/// How far the foot stays off the line of the shin with the toes pointed, radians.
const POINTED: f64 = 0.35;

/// Strokes per second of one arm, easy and in a hurry (Schnitzler et al. 2021, table 3).
pub(crate) const CRAWL: [f64; 2] = [0.51, 0.765];
/// Kicks per second below the surface. Trained swimmers make 53 a minute (Strzala et al. 2012).
const FROG: [f64; 2] = [0.62, 0.88];
/// Beats of each leg for one stroke of the arms.
const FLUTTER: f64 = 3.;
/// Sculls and kicks per second of somebody who treads water.
const TREAD: f64 = 1.;
/// What turns somebody over, N m: both hands with the 50 N that they pull with, 0.6 m off.
const HEAVE: f64 = 60.;

/// How a swimmer moves now.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Swim {
    /// 0 upright, a quarter turn flat on the chest, more goes down. Radians, and rad/s.
    pub tilt: f64,
    pub spin: f64,
    /// Where arms and legs are in their cycles, 0 to 1.
    pub arms: f64,
    pub legs: f64,
    /// 0 treads water, 1 swims.
    pub flat: f64,
    /// 0 at the surface, where the arms pull, 1 below it, where the legs kick.
    pub dive: f64,
    /// The same for each arm: 0 pulls, 1 stays stretched out ahead.
    pub reach: [f64; 2],
    /// How square the hands are to the way down at the catch, 0 to 1, which lifts the chest.
    pub press: f64,
    /// How much faster the legs beat down than up, 0 to 1. That lifts the legs.
    pub beat: f64,
    /// How hard they turn over to the front, -1 to 1. 0 where the body lies as it should.
    pub tip: f64,
    /// How hands and feet push the body over to the front, -1 to 1.
    pub steer: f64,
    /// How far the legs of somebody upright swing back, as a rudder.
    pub rudder: f64,
    /// Which way they push somebody who treads water, -1 ahead to 1 back.
    pub back: f64,
}

/// An arm or a leg.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Limb {
    /// Shoulder, elbow and wrist, or hip, knee and ankle.
    pub at: [Vec3; 3],
    /// Wrist to fingers or heel to toes, and where the palm or the sole looks.
    pub along: Vec3,
    pub face: Vec3,
    /// Where the elbow or the knee goes.
    pub pole: Vec3,
}

/// Time, then out, up the body and to the front, from the shoulder to the wrist: entry, glide,
/// catch, sweep in, out to the hip and back, timed after table 4 of Schnitzler et al. 2021.
const CRAWL_ARM: [[f64; 4]; 9] = [
    [0.00, -0.02, 0.47, 0.08],
    [0.14, 0.02, 0.47, 0.14],
    [0.27, 0.17, 0.35, 0.31],
    [0.39, 0.04, 0.12, 0.46],
    [0.50, -0.27, -0.10, 0.41],
    [0.64, -0.10, -0.33, 0.34],
    [0.77, 0.09, -0.47, 0.04],
    [0.845, 0.16, -0.18, -0.17],
    [0.925, 0.13, 0.20, -0.13],
];
/// Shares of a cycle until which a hand glides and is deep, and seconds from pull to scull.
/// Assumed.
const AHEAD: f64 = 0.14;
const PULLS: f64 = 0.55;
const GOES_OVER: [f64; 2] = [0.15, 0.4];
/// Tilt from which on they lie flat, radians. A crawl settles at 1.2 to 1.3.
const LEVEL: f64 = 1.2;
/// How far these swimmers get in one cycle, m (table 3).
const GAIN: f64 = 1.5;
/// The share of a kick in which the legs stay stretched.
const GLIDES: f64 = 0.40;
/// Hip to ankle in the kick of breaststroke: glide, heels up, feet out, and push.
const FROG_LEG: [[f64; 4]; 7] = [
    [0.00, 0.01, -0.862, 0.00],
    [GLIDES, 0.01, -0.862, 0.00],
    [0.62, 0.05, -0.560, -0.05],
    [0.74, 0.10, -0.350, -0.08],
    [0.81, 0.22, -0.370, -0.06],
    [0.90, 0.24, -0.660, -0.02],
    [0.97, 0.05, -0.855, 0.00],
];
/// The same under somebody upright, one leg after the other.
const TREAD_LEG: [[f64; 4]; 5] = [
    [0.00, 0.05, -0.80, 0.06],
    [0.28, 0.08, -0.62, 0.12],
    [0.50, 0.20, -0.46, 0.16],
    [0.68, 0.26, -0.60, 0.13],
    [0.86, 0.14, -0.77, 0.07],
];

/// A closed curve through such points.
fn path(keys: &[[f64; 4]], p: f64) -> Vec3 {
    let n = keys.len();
    let p = p.rem_euclid(1.);
    let i = keys.iter().rposition(|k| k[0] <= p).unwrap_or(n - 1);
    let key = |j: isize| {
        let turns = j.div_euclid(n as isize);
        let k = keys[j.rem_euclid(n as isize) as usize];
        (k[0] + turns as f64, [k[1], k[2], k[3]])
    };
    let i = i as isize;
    let [a, b, c, d] = [key(i - 1), key(i), key(i + 1), key(i + 2)];
    let long = c.0 - b.0;
    let s = (p - b.0) / long;
    let slope = |u: (f64, Vec3), v: (f64, Vec3)| scale(sub(v.1, u.1), long / (v.0 - u.0));
    let (u, v) = (slope(a, c), slope(b, d));
    let (s2, s3) = (s * s, s * s * s);
    [0, 1, 2].map(|k| {
        (2. * s3 - 3. * s2 + 1.) * b.1[k]
            + (s3 - 2. * s2 + s) * u[k]
            + (3. * s2 - 2. * s3) * c.1[k]
            + (s3 - s2) * v[k]
    })
}
/// So much of each way.
fn shared([a, b, c]: [Vec3; 3], [x, y, z]: [f64; 3]) -> Vec3 {
    add(add(scale(a, x), scale(b, y)), scale(c, z))
}
/// Shares of pull and beat at the surface, scull and kick below it, and scull and step upright.
/// `flat` goes from the last to the others, and `dive` from the first to the second.
fn does(flat: f64, dive: f64) -> [f64; 3] {
    [flat * (1. - dive), flat * dive, 1. - flat]
}
/// 0 outside of `from` to `to`, 1 inside, with soft ends `soft` wide.
fn within(p: f64, from: f64, to: f64, soft: f64) -> f64 {
    smooth((p - from) / soft + 0.5) * smooth((to - p) / soft + 0.5)
}
fn unit(a: Vec3) -> Vec3 {
    unit_or(a, Y)
}
/// A way of the limb on the side `i`, out from the body.
fn out(i: usize, [x, y, z]: Vec3) -> Vec3 {
    [SIGN[i] * x, y, z]
}
fn rest(joint: Joint) -> Vec3 {
    let [l, r] = [Joint::ThighL, Joint::ThighR].map(|j| PERSON.heads[j as usize]);
    sub(PERSON.heads[joint as usize], scale(add(l, r), 0.5))
}
/// A hand in line with the forearm, turned by up to `most` radians so that the palm looks to
/// `face`. `hinge` is what the forearm turns about in its stroke.
fn palm(limb: Vec3, hinge: Vec3, face: Vec3, most: f64) -> (Vec3, Vec3) {
    let limb = unit(limb);
    let base = unit_or(cross(hinge, limb), Z);
    let axis = cross(base, unit_or(face, base));
    let angle = norm(axis).atan2(dot(base, face)).min(most);
    let by = turn(unit_or(axis, X), angle);
    (rotate(by, limb), rotate(by, base))
}

impl Swim {
    /// Roll of the shoulders to the right, radians. The returning arm is up.
    pub fn roll(&self) -> f64 {
        let pulls = 1. - 0.5 * (self.reach[0] + self.reach[1]);
        0.65 * self.level() * pulls * (TAU * (self.arms - 0.885)).cos()
    }
    /// Radians by which a collarbone rises: the shoulder goes ahead with a reaching hand.
    pub fn shrug(&self, i: usize) -> f64 {
        let p = self.arms + 0.5 * i as f64;
        self.level() * (0.38 * (1. - self.reach[i]) * (TAU * (p - 0.1)).cos() + 0.3 * self.reach[i])
    }
    pub fn arm(&self, i: usize) -> Limb {
        let shares = does(self.level(), self.reach[i]);
        let [crawl, below, tread] = shares;
        let p = (self.arms + 0.5 * i as f64).rem_euclid(1.);
        let root = rest([Joint::UpperArmL, Joint::UpperArmR][i]);
        let root = add(root, [0., COLLAR * self.shrug(i).sin(), 0.]);
        let root = rotate(turn(Y, self.roll()), root);
        // Hands that scull go in and out with the palms askew.
        let (s, c) = (TAU * self.arms).sin_cos();
        let scull = [
            0.16 + 0.17 * s,
            -0.26 + 0.03 * (2. * TAU * self.arms).sin(),
            0.22 - 0.2 * self.steer,
        ];
        let ahead = [-0.10 + 0.07 * s, 0.46, 0.02];
        // Who does not lie flat yet reaches out along the surface and not up into the air.
        let off = (LEVEL - self.tilt).clamp(0., LEVEL);
        let dips = |v: Vec3| rotate(turn(X, off * (0.3 + 0.7 * smooth((v[1] + 0.1) / 0.4))), v);
        let ways = [dips(path(&CRAWL_ARM, p)), dips(ahead), scull];
        let mut to = shared(ways, shares);
        // A hand goes around the shoulder: straight through it, the arm would turn over.
        to[0] += crawl * norm(ways[0]) + below * norm(ways[1]) + tread * norm(scull) - norm(to);

        // The elbow stays high: ahead of the hand in the pull, over it in the air.
        let on = if p < 0.5 { p + 1. } else { p };
        let on = within(on, 0.74, 1., 0.12);
        let high = midway([0.5, 0.8, -0.2], [0.2, -0.4, -1.], on);
        let pole = out(
            i,
            shared([high, [0.9, 0., -0.3], [0.6, -0.6, -0.4]], shares),
        );
        let (elbow, wrist) = bend(root, add(root, out(i, to)), ARM, pole);

        // The palm looks half way between back and its way, so it pulls while it sweeps.
        const STEP: f64 = 0.01;
        let [next, last] = [p + STEP, p - STEP].map(|p| path(&CRAWL_ARM, p));
        let goes = add(scale(sub(next, last), 0.5 / STEP), [0., GAIN, 0.]);
        let lift = 0.9 * self.press * within(p, 0.08, 0.36, 0.1);
        let pulls = add(add([0., -1., 0.], scale(unit(goes), 0.9)), [0., 0., lift]);
        let foil = [-0.8 * self.steer * c, 0., 1.];
        let flat = [0.75 * c, -1., 0.3 * self.back - 0.5 * self.steer];
        let face = out(i, shared([pulls, foil, flat].map(unit), shares));
        let most = crawl * 0.9 * within(p, 0.12, 0.76, 0.12) + 0.8 * (tread + below);
        // The forearm swings out and ahead through the air with the palm to the back.
        let back = crawl * within(p, 0.80, 0.94, 0.1);
        let [x, _, z] = midway([1., 0., 0.8 * crawl], [0., 0., -1.], back);
        let (along, face) = palm(sub(wrist, elbow), [x, 0., SIGN[i] * z], face, most);
        Limb {
            at: [root, elbow, wrist],
            along,
            face,
            pole,
        }
    }
    pub fn leg(&self, i: usize) -> Limb {
        let root = rest([Joint::ThighL, Joint::ThighR][i]);
        let root = rotate(turn(Y, 0.5 * self.roll()), root);
        let tuck = self.tuck();
        let shares = does(self.level(), self.dive).map(|v| v * (1. - tuck));
        let [crawl, below, tread] = shares;

        // Down from 0 to 0.5 of the beat, and up again.
        let q = (self.legs + 0.5 * i as f64).rem_euclid(1.);
        let down = 0.5 - 0.2 * self.beat;
        let q = if q < down {
            0.5 * q / down
        } else {
            0.5 + 0.5 * (q - down) / (1. - down)
        };
        // The knee is bent while the leg goes down, so that the shin pushes back.
        let wide = 0.05 + 0.09 * self.beat;
        let bent = 0.012 + 0.6 * wide * (0.5 + 0.5 * (TAU * (q - 0.12)).cos()).powi(2);
        let flutter = [0., -0.867 + bent, -wide * (TAU * q).cos()];
        let k = self.legs;
        let frog = path(&FROG_LEG, k);
        let j = self.legs + 0.5 * i as f64;
        let steps = rotate(turn(X, 0.35 * self.rudder), path(&TREAD_LEG, j));
        let to = shared([flutter, frog, steps], shares);
        let to = add(to, scale([0.05, -0.36, 0.20], tuck));

        let drawn = [0.7 * within(k.rem_euclid(1.), 0.40, 0.95, 0.2), 0., 1.];
        let pole = shared([Z, drawn, [0.3, 0.3, 1.]], [crawl, below, tread + tuck]);
        let pole = out(i, pole);
        let (knee, ankle) = bend(root, add(root, out(i, to)), LEG, pole);

        // Toes pointed, or the sole square to the push. Few turn their feet all the way.
        let shin = unit(sub(ankle, knee));
        // The front of a shin is square to the axis of its knee.
        let front = unit_or(cross(shin, cross(sub(root, ankle), pole)), Z);
        let (s, c) = POINTED.sin_cos();
        let toes = add(scale(shin, c), scale(front, s));
        let square = 0.75 * below * within(k.rem_euclid(1.), 0.76, 0.96, 0.08)
            + tread * within(j.rem_euclid(1.), 0.46, 0.95, 0.12);
        let along = unit_or(midway(toes, out(i, [0.75, -0.1, 0.6]), square), toes);
        let askew = 0.3 * self.back * tread + 0.5 * self.steer * (tread + below);
        let pointed = sub(scale(shin, s), scale(front, c));
        let sole = midway(pointed, [0., -1., askew], square);
        let face = unit_or(sub(sole, scale(along, dot(sole, along))), DOWN);
        Limb {
            at: [root, knee, ankle],
            along,
            face,
            pole,
        }
    }
    /// How far the limbs may do as in a flat body. Until then they hold the body up.
    fn level(&self) -> f64 {
        self.flat * smooth((self.tilt - 0.4) / 0.6).max(self.dive)
    }
    /// How far the knees are drawn up to turn over. A crawl starts with a kick.
    fn tuck(&self) -> f64 {
        ((self.tip.abs() - 0.6) / 0.4).max(0.) * (1. - self.flat * (1. - self.dive))
    }
    /// The turn from the axes of the body to those of the world.
    pub fn body(&self, yaw: f64) -> Quat {
        compose(turn(Y, yaw), turn(X, self.tilt))
    }
    /// Beat arms and legs for `h` seconds, `strokes` a second in a crawl, at a share `hurry` of the
    /// hardest pace. `harder` is for somebody who treads water, and `below` for who dives.
    fn beat(&mut self, strokes: f64, hurry: f64, harder: f64, below: bool, h: f64) {
        let [left, right] = self.reach;
        let reach = if below { left.min(right) } else { 0. };
        // Outstretched hands scull faster than those that hold somebody up.
        let [crawl, sculls, tread] = does(self.level(), reach);
        let arms = strokes * crawl + 2. * TREAD * sculls + TREAD * harder * tread;
        let [crawl, below, tread] = does(self.level(), self.dive);
        let kicks = mix(FROG[0], FROG[1], hurry);
        let legs = FLUTTER * strokes * crawl + kicks * below + TREAD * harder * tread;
        self.arms = (self.arms + h * arms).rem_euclid(1.);
        self.legs = (self.legs + h * legs).rem_euclid(1.);
    }
}

/// A piece of the body: its shape, its share of the mass and its density in kg/m³.
struct Piece {
    form: Form,
    share: f64,
    density: f64,
}
const fn piece(form: Form, share: f64, density: f64) -> Piece {
    Piece {
        form,
        share,
        density,
    }
}
const fn rod(radius: f64, length: f64, share: f64, density: f64) -> Piece {
    piece(Form::Rod { radius, length }, share, density)
}
const fn plate(size: Vec3, share: f64, density: f64) -> Piece {
    piece(Form::Block { size }, share, density)
}
/// Masses from de Leva 1996 for men, densities from Dempster 1955. Sizes with clothes.
const HEAD: Piece = piece(Form::Ball { radius: 0.11 }, 0.0694, 1110.);
/// Its density follows from that of the whole body: here is the air.
const CHEST: Piece = rod(0.165, 0.34, 0.1596, 0.);
const BELLY: Piece = rod(0.155, 0.36, 0.2750, 1020.);
const UPPER_ARM: Piece = rod(0.050, 0.25, 0.0271, 1070.);
const FOREARM: Piece = rod(0.042, 0.26, 0.0162, 1130.);
/// 165 cm² (Schnitzler et al. 2021, table 1).
const HAND: Piece = plate([0.087, 0.190, 0.025], 0.0061, 1160.);
const THIGH: Piece = rod(0.080, 0.42, 0.1416, 1050.);
const SHIN: Piece = rod(0.058, 0.44, 0.0433, 1090.);
const FOOT: Piece = plate([0.105, 0.295, 0.070], 0.0137, 1100.);

impl Piece {
    fn volume(&self, mass: f64) -> f64 {
        self.share * mass / self.density
    }
    /// Half of its height when its long axis rises by `up`.
    fn half(&self, up: f64) -> f64 {
        match self.form {
            Form::Ball { radius } => radius,
            Form::Rod { radius, length } => {
                radius * (1. - up * up).max(0.).sqrt() + 0.5 * length * up.abs()
            }
            Form::Block { size } => 0.5 * (size[2] + (size[1] - size[2]) * up.abs()),
        }
    }
}

/// What somebody in the water is told.
pub(crate) struct Around {
    /// Mass of the body and of what it carries, kg.
    pub mass: f64,
    pub load: f64,
    pub gravity: f64,
    /// Height of the surface over the hips, m, and velocity of the water.
    pub over: f64,
    pub flow: Vec3,
    /// Drag of the clothes over that of a swimsuit.
    pub cloth: f64,
    pub yaw: f64,
    pub water: water::WaterBody,
}

/// Which part of the body pushed the water: the trunk, the arms, the legs.
pub(crate) const PARTS: usize = 5;
/// Force of water and weight, the moment that tilts, and what each part got and where.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Felt {
    pub force: Vec3,
    pub moment: f64,
    pub parts: [(Vec3, Vec3); PARTS],
    /// Both hands and both feet.
    pub edges: [Edge; EDGES],
}

/// Hands and feet, whose edges draw air under. The first belongs to the second part, and so on.
pub(crate) const EDGES: usize = PARTS - 1;
/// Place from the hips, way through the water, long axis, area across its way in m², what that
/// opens, see [`Form::opens`], the share in the water, and the drag, N.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Edge {
    pub at: Vec3,
    pub velocity: Vec3,
    pub long: Vec3,
    pub shadow: f64,
    pub opens: f64,
    pub wet: f64,
    pub drag: f64,
}
/// What one of them does to the water in a tick.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Breaks {
    entry: Entry,
    /// Air that it leaves behind, m³, and the sums of its places and speeds, times that.
    pub air: f64,
    pub left: [Vec3; 2],
    /// Water that it throws, m³, and its places, long axes, widths and speeds up, times that.
    pub thrown: f64,
    pub from: [Vec3; 2],
    pub wide: f64,
    pub up: f64,
}
impl Breaks {
    /// Start above the surface, ready to detect water entry.
    pub fn dry() -> Self {
        let mut b = Self::default();
        b.entry.go([0.; 3], [0.; 2], 0., 0., 0., 0.);
        b
    }
    /// Go on into a new tick.
    pub fn next(self) -> Self {
        Self {
            entry: self.entry,
            ..Self::default()
        }
    }
    pub fn go(&mut self, e: &Edge, hip: Vec3, gravity: f64, h: f64) {
        let size = [e.shadow, e.opens];
        let b = self.entry.go(e.velocity, size, e.wet, e.drag, gravity, h);
        let at = add(hip, e.at);
        let sum = |[a, b]: [Vec3; 2], c: Vec3, d: Vec3, m: f64| {
            [add(a, scale(c, m)), add(b, scale(d, m))]
        };
        self.air += b.air;
        self.left = sum(self.left, at, e.velocity, b.air);
        self.thrown += b.thrown;
        self.from = sum(self.from, at, e.long, b.thrown);
        self.wide += b.thrown * (e.shadow / PI).sqrt();
        self.up += b.thrown * b.speed;
    }
}

/// One piece at a moment: the middle, the long axis and the flat side.
#[derive(Clone, Copy, Default)]
struct Placed {
    at: Vec3,
    long: Vec3,
    face: Vec3,
}
type Body = [(usize, Piece, Placed); 15];

fn pieces(s: &Swim) -> Body {
    let part = |a: Vec3, b: Vec3| Placed {
        at: scale(add(a, b), 0.5),
        long: unit_or(sub(b, a), Y),
        face: Z,
    };
    let flat = |a: Vec3, l: &Limb, far: f64| Placed {
        at: add(a, scale(l.along, far)),
        long: l.along,
        face: l.face,
    };
    let trunk = |y: f64, z: f64| Placed {
        at: [0., y, z],
        long: Y,
        face: Z,
    };
    let ([a, b], [c, d]) = ([s.arm(0), s.arm(1)], [s.leg(0), s.leg(1)]);
    // Eyes that look ahead bring the head back.
    let head = trunk(0.75, 0.05 - 0.13 * s.flat);
    // The sole is a little below the ankle.
    let sole = |l: &Limb| flat(add(l.at[2], scale(l.face, 0.06)), l, 0.07);
    [
        (0, HEAD, head),
        (0, CHEST, trunk(0.40, 0.)),
        (0, BELLY, trunk(0.10, 0.)),
        (1, UPPER_ARM, part(a.at[0], a.at[1])),
        (1, FOREARM, part(a.at[1], a.at[2])),
        (1, HAND, flat(a.at[2], &a, 0.09)),
        (2, UPPER_ARM, part(b.at[0], b.at[1])),
        (2, FOREARM, part(b.at[1], b.at[2])),
        (2, HAND, flat(b.at[2], &b, 0.09)),
        (3, THIGH, part(c.at[0], c.at[1])),
        (3, SHIN, part(c.at[1], c.at[2])),
        (3, FOOT, sole(&c)),
        (4, THIGH, part(d.at[0], d.at[1])),
        (4, SHIN, part(d.at[1], d.at[2])),
        (4, FOOT, sole(&d)),
    ]
}

/// What the water does to a body that went from `was` to `now` in `h` seconds.
pub(crate) fn feel(was: &Swim, now: &Swim, velocity: Vec3, a: &Around, h: f64) -> Felt {
    let (old, new) = (was.body(a.yaw), now.body(a.yaw));
    let [x, z] = side(a.yaw, 0);
    let left = [x, 0., z];
    let (from, to) = (pieces(was), pieces(now));
    let solid = to.iter().filter(|p| p.1.density > 0.);
    let others: f64 = solid.map(|p| p.1.volume(a.mass)).sum();
    let mut felt = Felt {
        force: [0., -(a.mass + a.load) * a.gravity, 0.],
        ..Felt::default()
    };
    for ((part, piece, p), (_, _, q)) in to.iter().zip(&from) {
        let at = rotate(new, p.at);
        let long = rotate(new, p.long);
        let weight = piece.share * a.mass * a.gravity;
        let half = piece.half(long[1]);
        let wet = ((a.over - at[1] + half) / (2. * half)).clamp(0., 1.);
        let mut force = [0.; 3];
        let mut edge = Edge {
            at,
            long,
            ..Edge::default()
        };
        if wet > 0. {
            let volume = if piece.density > 0. {
                piece.volume(a.mass)
            } else {
                a.mass / a.water.density - others
            };
            let own = scale(sub(at, rotate(old, q.at)), 1. / h);
            let u = sub(a.flow, add(velocity, own));
            // Fresh water meets a limb only as far as it moves by itself.
            let moves = norm(own) / (norm(own) + norm(sub(a.flow, velocity))).max(1e-9);
            let fresh = |k: usize| 1. + (FRESH[k] - 1.) * moves;
            let across = sub(u, scale(long, dot(u, long)));
            let pushed = match piece.form {
                // Askew water pushes a rod only across. Along it is one drag for the body.
                Form::Rod { radius, .. } => {
                    let fresh = if radius < 0.06 { fresh(2) } else { 1. };
                    let fast = norm(across);
                    scale(across, 500. * fresh * piece.form.areas(fast)[1] * fast)
                }
                Form::Ball { .. } => piece.form.force(across),
                Form::Block { .. } => {
                    let face = rotate(new, p.face);
                    let axes = [cross(long, face), long, face];
                    let way = axes.map(|axis| dot(u, axis));
                    let pushed = shared(axes, piece.form.force(way));
                    let pushed = scale(pushed, fresh(usize::from(*part > 2)));
                    edge.velocity = scale(u, -1.);
                    edge.shadow = piece.form.shadow(way);
                    // Fingers and toes are round. Palms and soles are flat.
                    edge.opens = piece.form.opens(way, [false, false, true]);
                    edge.wet = wet;
                    edge.drag = wet * norm(pushed);
                    pushed
                }
            };
            let pushed = scale(pushed, wet);
            force = add(pushed, [0., wet * volume * water::WATER * a.gravity, 0.]);
            felt.parts[*part].1 = add(felt.parts[*part].1, pushed);
        }
        if matches!(piece.form, Form::Block { .. }) {
            felt.edges[*part - 1] = edge;
        }
        // The weight of the whole is in the force already.
        felt.force = add(felt.force, force);
        felt.moment += dot(cross(at, sub(force, [0., weight, 0.])), left);
        let share = 1. / to.iter().filter(|t| t.0 == *part).count() as f64;
        felt.parts[*part].0 = add(felt.parts[*part].0, scale(at, share));
    }
    // Along the body, where the trunk is wet.
    let long = rotate(new, Y);
    let along = dot(sub(a.flow, velocity), long);
    let wet = ((a.over - 0.25 * long[1] + 0.2) / 0.4).clamp(0., 1.);
    let slide = scale(long, wet * a.cloth * a.water.glide * along * along.abs());
    felt.force = add(felt.force, slide);
    felt.moment += dot(cross(rotate(new, [0., 0.25, 0.]), slide), left);
    felt.parts[0].1 = add(felt.parts[0].1, slide);
    felt
}

/// What the swimmer wants.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Aims {
    /// 0 stays where they are, 1 swims.
    pub go: f64,
    /// 0 an easy pace, 1 as hard as they can.
    pub hurry: f64,
    /// How often each arm goes in a crawl, 1/s.
    pub strokes: f64,
    /// Below the surface on purpose.
    pub below: bool,
    /// The way to swim below the surface, radians over the level.
    pub climb: f64,
    /// Eyes over the water, m, and how fast they rise, m/s.
    pub eyes: f64,
    pub rise: f64,
    /// Speed through the water, m/s: level ahead, and head first.
    pub drift: f64,
    pub speed: f64,
    /// As high out of the water as they can.
    pub up: bool,
    /// Knees in the air.
    pub dry: bool,
}

impl Swim {
    /// Move the limbs for `h` seconds to get what is wanted.
    pub fn stroke(&mut self, want: Aims, h: f64) {
        let ease = |now: f64, to: f64, time: f64| now + (to - now) * (h / time).min(1.);
        let below = f64::from(want.below);
        self.flat = ease(self.flat, want.go.max(below), 0.45);
        self.dive = ease(self.dive, below, 0.4);
        // Someone whose mouth gets under water comes up a little steeper.
        let low = (0.10 - want.eyes).clamp(-0.05, 0.3);
        let crawl = FRAC_PI_2 - 0.10 - 0.8 * low;
        let kick = FRAC_PI_2 - want.climb;
        let to = 0.04 * (1. - self.flat) + self.flat * (crawl + (kick - crawl) * self.dive);
        let off = to - self.tilt;
        let ask = (6. * off - 1.5 * self.spin).clamp(-1., 1.);
        let surface = self.flat * (1. - self.dive);
        // Treading lets the trunk rock with each stroke. Trim sooner when flat.
        let trim = (off.abs() - 0.1 * (2. - want.go.max(below))) / 0.25;
        self.tip = ease(self.tip, ask * trim.clamp(0., 1.), 0.1);
        let press = (0.25 - ask + 4. * low - want.rise).clamp(0., 1.);
        self.press = ease(self.press, press, 0.1);
        self.beat = ease(self.beat, ask.max(0.), 0.1);
        self.steer = ease(self.steer, ask * (1. - surface), 0.1);
        let rudder = self.steer * (1. - want.speed / 0.12).clamp(-1., 1.);
        self.rudder = ease(self.rudder, rudder, 0.1);
        self.back = ease(self.back, (4. * want.drift).clamp(-1., 1.), 0.2);
        let harder = if want.up {
            1.6
        } else {
            (1. + 4. * (0.10 - want.eyes) - 0.8 * want.rise).clamp(0.6, 1.5)
        };
        let legs = self.legs;
        self.beat(want.strokes, want.hurry, harder, want.below, h);
        // Each arm goes over where the hand is ahead in both, but never in the air: it would whip.
        for (i, reach) in self.reach.iter_mut().enumerate() {
            let time = match (self.arms + 0.5 * i as f64).rem_euclid(1.) {
                p if p < AHEAD => GOES_OVER[0],
                p if want.below && (p < PULLS || *reach > 0.) => GOES_OVER[1],
                _ => continue,
            };
            *reach += (below - *reach).clamp(-h / time, h / time);
        }
        // Legs in the air stay stretched. The heels come up when the kick is in the water.
        if want.dry && want.below && legs <= GLIDES {
            self.legs = self.legs.min(GLIDES);
        }
    }
}

impl Person {
    /// `h` seconds in deep water, `ahead` seconds into the tick.
    pub(crate) fn swim(&mut self, ground: &dyn Ground, ahead: f64, h: f64) {
        let (g, m) = (self.gravity, self.mass());
        (self.sway, self.pull) = ([0.; 2], [0.; 2]);
        (self.spring, self.run) = (None, false);
        for i in 0..2 {
            self.leave(i);
            self.feet[i].time = 1.;
        }
        let want = len(self.wish) > 0.05;
        // They swim head first, wherever they look.
        if want {
            self.aim = self.wish[0].atan2(self.wish[1]);
        }
        self.turn(0.5 + 12. * self.swim.flat, h);

        let over = self.wet.top - self.hip[1];
        let down = self.intent.crouch;
        self.below = down || (want && over > if self.below { 0.5 } else { 1.1 });
        // Room for the head on the way down.
        let room = self.hip[1] - ground.height(self.hip[0], self.hip[2]) - 0.3;
        let climb = if self.intent.jump {
            1.
        } else if down {
            // Straight down from the surface, pushed by the legs in the air, then flatter.
            let flatter = 0.85 + 0.45 * ((1.1 - over) / 0.5).clamp(0., 1.);
            -if want { flatter } else { 1.3 } * room.clamp(0., 1.)
        } else {
            // Who dived stays at that depth. Who fell in comes up.
            self.kept
                .map_or(1., |y| (2. * (y - self.hip[1])).clamp(-0.45, 0.45))
        };
        if down || !self.below || self.intent.jump && self.kept.is_some() {
            self.kept = self.below.then_some(self.hip[1]);
        }
        let was = self.swim;
        self.swim.tilt += self.swim.spin * h;
        let body = self.swim.body(self.yaw);
        let eyes = rotate(body, [0., 0.74, 0.06 - 0.08 * self.swim.flat])[1] - over;
        let flow = [self.wet.flow[0], 0., self.wet.flow[1]];
        let through = sub(self.velocity, flow);
        let hurry = (self.wind_left.left / 0.2).min(1.) * f64::from(self.intent.run);
        let aims = Aims {
            go: f64::from(want),
            hurry,
            strokes: mix(self.build.strokes, self.build.strokes_run, hurry),
            below: self.below,
            climb,
            eyes,
            rise: self.velocity[1],
            speed: dot(through, rotate(body, Y)),
            drift: dot(through, rotate(turn(Y, self.yaw), Z)),
            up: self.intent.jump,
            dry: rotate(body, [0., -0.5, 0.])[1] > over,
        };
        self.swim.stroke(aims, h);
        let around = Around {
            mass: self.build.mass,
            load: self.build.load,
            gravity: g,
            over,
            flow,
            cloth: self.build.clothes,
            yaw: self.yaw,
            water: self.water_body,
        };
        let felt = feel(&was, &self.swim, self.velocity, &around, h);
        let inertia = |s: &Swim| mix(INERTIA[0], INERTIA[1], s.tuck());
        self.swim.spin = (self.swim.spin * inertia(&was)
            + (felt.moment + HEAVE * self.swim.tip) * h)
            / inertia(&self.swim);
        self.velocity = add(self.velocity, scale(felt.force, h / m));
        let weight = [0., -m * g * h, 0.];
        self.books.weight = add(self.books.weight, weight);
        self.books.water = add(self.books.water, sub(scale(felt.force, h), weight));
        for (sum, (at, push)) in self.washed.iter_mut().zip(felt.parts) {
            let push = scale(push, -h);
            let size = norm(push);
            sum.0 = add(sum.0, scale(add(self.hip, at), size));
            sum.1 = add(sum.1, push);
            sum.2 += size;
        }
        for (b, e) in self.breaks.iter_mut().zip(&felt.edges) {
            b.go(e, self.hip, g, h);
        }
        self.hip = add(self.hip, scale(self.velocity, h));

        // The bed, under the head, the hips and the feet.
        let body = self.swim.body(self.yaw);
        for (up, thick) in [(0.80, 0.13), (0., 0.20), (-0.85, 0.10)] {
            let p = add(self.hip, rotate(body, [0., up, 0.]));
            let deep = ground.height(p[0], p[2]) + thick - p[1];
            if deep > 0. {
                self.hip[1] += deep.min(1.5 * h);
                let j = [0., (-self.velocity[1]).max(0.) * m, 0.];
                self.velocity[1] = self.velocity[1].max(0.);
                self.books.feet = add(self.books.feet, j);
                self.lay([p[0], p[1] - thick, p[2]], Y, scale(j, -1.));
            }
        }
        self.collide(ground, ahead, h);
        self.level = self.hip[1] - STAND;
        for i in 0..2 {
            let leg = self.swim.leg(i);
            let sole = add(scale(leg.face, ANKLE), scale(leg.along, BEHIND));
            let at = add(self.hip, rotate(body, add(leg.at[2], sole)));
            let f = &mut self.feet[i];
            (f.at, f.from, f.yaw) = (at, at, self.yaw);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every() -> impl Iterator<Item = Swim> {
        [
            [0., 0., 0.],
            [1., 0., 0.],
            [1., 1., 0.],
            [1., 0.5, 0.],
            [0.5, 0.3, 0.],
            [1., 1., -1.],
            [0., 0., 0.6],
        ]
        .into_iter()
        .flat_map(|[flat, dive, tip]| {
            (0..200).map(move |k| {
                let p = f64::from(k) / 200.;
                Swim {
                    arms: p,
                    legs: p,
                    flat,
                    dive,
                    reach: [dive; 2],
                    tilt: 1.3,
                    press: 0.5,
                    beat: 0.5,
                    steer: 0.9,
                    tip,
                    ..Swim::default()
                }
            })
        })
    }

    #[test]
    fn limbs_keep_their_length_and_never_jump() {
        let mut last: Option<(Swim, [Limb; 4])> = None;
        for s in every() {
            let now = [s.arm(0), s.arm(1), s.leg(0), s.leg(1)];
            for (k, l) in now.iter().enumerate() {
                let long = if k < 2 { ARM } else { LEG };
                for j in 0..2 {
                    assert!((norm(sub(l.at[j + 1], l.at[j])) - long[j]).abs() < 1e-9);
                }
                assert!(dot(l.along, l.face).abs() < 1e-9 && (norm(l.face) - 1.).abs() < 1e-9);
                let folded = norm(sub(l.at[2], l.at[0]));
                assert!(folded > 0.2, "limb {k} is folded to {folded} m at {s:?}");
            }
            if let Some((was, old)) =
                last.filter(|(was, _)| (was.flat, was.dive, was.tip) == (s.flat, s.dive, s.tip))
            {
                let step = s.arms - was.arms;
                for (a, b) in now.iter().zip(&old) {
                    for j in 0..3 {
                        let fast = norm(sub(a.at[j], b.at[j])) / step;
                        assert!(fast < 10., "joint {j} goes {fast} m in a cycle at {s:?}");
                    }
                    let turn = norm(sub(a.face, b.face)).max(norm(sub(a.along, b.along)));
                    assert!(turn < 0.65, "a hand or foot turns by {turn} at {s:?}");
                }
            }
            last = Some((s, now));
        }
    }

    #[test]
    fn the_pieces_are_a_whole_body() {
        let all: f64 = pieces(&Swim::default()).iter().map(|p| p.1.share).sum();
        assert!((all - 1.).abs() < 1e-3, "{all}");
    }

    #[test]
    fn lungs_turn_a_body_that_lies_still_upright() {
        // Feet of men sink with some 10 to 20 N m about their lungs.
        let still = Swim {
            tilt: FRAC_PI_2,
            flat: 1.,
            ..Swim::default()
        };
        let around = Around {
            mass: 80.,
            load: 0.,
            gravity: 9.81,
            over: 3.,
            flow: [0.; 3],
            cloth: 1.,
            yaw: 0.,
            water: water::WaterBody::default(),
        };
        let felt = feel(&still, &still, [0.; 3], &around, 1. / 240.);
        assert!((-30.0..-8.0).contains(&felt.moment), "{} N m", felt.moment);
        let up = felt.force[1];
        assert!((8.0..16.0).contains(&up), "floats up with {up} N");
    }

    #[test]
    fn a_hand_gets_the_force_that_was_measured() {
        // Schnitzler et al. 2021, tables 3 and 5, low expertise: pace, strokes in a
        // minute and N s in a cycle. The hand was fitted to these.
        for (v, rate, impulse) in [
            (0.75, 30.63, 78.2),
            (0.91, 36.23, 87.9),
            (1.01, 38.64, 86.1),
            (1.21, 45.9, 83.7),
        ] {
            let mut s = Swim {
                tilt: 1.35,
                flat: 1.,
                ..Swim::default()
            };
            let around = Around {
                mass: 80.,
                load: 0.,
                gravity: 9.81,
                over: 0.25,
                flow: [0.; 3],
                cloth: 1.,
                yaw: 0.,
                water: water::WaterBody::default(),
            };
            let (h, hurry) = (1. / 240., (rate / 60. - CRAWL[0]) / (CRAWL[1] - CRAWL[0]));
            let mut sum = 0.;
            for _ in 0..(60. / rate / h) as usize {
                let was = s;
                s.beat(rate / 60., hurry, 1., false, h);
                sum += feel(&was, &s, [0., 0., v], &around, h).edges[0].drag * h;
            }
            assert!(
                (sum / impulse - 1.).abs() < 0.25,
                "{sum} N s at {v} m/s, measured {impulse}"
            );
        }
    }
}
