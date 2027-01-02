//! What can act between two bodies of a cluster. Each law knows two of them:
//! the one it pushes, `on`, and the one that gets the opposite, `from`.
use crate::bolts::bed::Bed;
use crate::bolts::contact::{Pile, Steel};
use crate::bolts::hex::{Dogs, Hex};
use crate::bolts::part::{Mat6, Part, Six, carried, first, last, moved, six, speed_at, turned};
use crate::bolts::thread::Thread;
use glam::{DMat3 as M3, DQuat as Q, DVec3 as V};
use std::f64::consts::PI;

pub enum Law {
    Thread(Engaged),
    Face(Face),
    Shank(Shank),
    Hold(Hold),
    Turn(Turn),
    Still(Still),
    Bed(Bed),
    Hex(Hex),
    Dogs(Dogs),
    Posts(Posts),
}
pub struct Link {
    pub on: usize,
    pub from: usize,
    pub law: Law,
    /// On `on`, about the fixed point, at the end of the last step.
    pub force: Six,
    /// One of the two is a plate that bends: how far each amplitude lifts the
    /// place where this acts.
    pub lifts: Vec<Six>,
    /// Not there at the moment.
    pub off: bool,
}
/// Two bodies as a law sees them at the start of a step.
pub(crate) struct Two<'a> {
    pub on: &'a Part,
    pub from: &'a Part,
    pub twist: [&'a Six; 2],
    pub h: f64,
    /// Bending of the plate, and how far that lifts the place.
    pub bends: &'a [Six],
    pub lift: f64,
}
impl Two<'_> {
    /// Anything closer than this can touch in this step.
    pub(crate) fn near(&self) -> f64 {
        let speed = |t: &Six| {
            let (v, w) = (speed_at(t, self.on.at).abs(), last(t).abs());
            v.x + v.y + v.z + 0.02 * (w.x + w.y + w.z)
        };
        1e-6 + 2. * self.h * (speed(self.twist[0]) + speed(self.twist[1]))
    }
    /// And this much more when a load has just come on a body that still
    /// stands. Only for faces that are as wide as they look: far from a tooth
    /// or a jaw its plane is not there.
    fn pushed(&self) -> f64 {
        let push = |p: &Part| {
            // One that has its own engine has no weight here.
            let force = first(&p.force).abs();
            let all = force.x + force.y + force.z;
            if all > 0. { all / p.weight() } else { 0. }
        };
        2. * self.h * self.h * (push(self.on) + push(self.from))
    }
}

/// The nut's teeth in the thread of a bolt. `on` is the nut, whose centre is
/// its place, and the thread of `from` runs along its Y.
pub struct Engaged {
    pub thread: Thread,
    /// Where height zero of the bolt's thread lies on its axis, and how far
    /// from there the bolt ends.
    pub root: f64,
    pub end: f64,
    pub pile: Pile,
    /// Force that shears one point off.
    pub strip: f64,
    /// Angle of each point on the nut, from +Z towards +X, with sine and cosine.
    ways: Vec<(f64, f64, f64)>,
}
impl Engaged {
    pub fn new(thread: Thread, points: Vec<V>, stiff: f64, rub: f64) -> Self {
        let ways = points
            .iter()
            .map(|p| {
                let a = p.x.atan2(p.z);
                (a, a.sin(), a.cos())
            })
            .collect();
        Self {
            thread,
            root: 0.,
            end: f64::INFINITY,
            pile: Pile::new(points, stiff, rub),
            strip: f64::INFINITY,
            ways,
        }
    }
    fn find(&mut self, two: &Two) {
        let near = two.near();
        let Self {
            thread, pile, ways, ..
        } = self;
        pile.clear();
        // All in the frame of the bolt. The nut's angle is one arctangent, and
        // each point lies close to where that puts it.
        let out = M3::from_quat(two.from.turn);
        let turn = out.transpose() * M3::from_quat(two.on.turn);
        let shift = out.transpose() * (two.on.at - two.from.at) - V::Y * self.root;
        let zero = two.from.at + out * (V::Y * self.root);
        let spin = turn.z_axis.x.atan2(turn.z_axis.z);
        let (s, c) = spin.sin_cos();
        for (i, (phase, sin, cos)) in ways.iter().enumerate() {
            let p = pile.points[i];
            let at = shift + turn * p.at;
            let close = 1. / (at.x * at.x + at.z * at.z).sqrt();
            // Sine of the small angle that is left, and the series of its arc.
            let ahead = (sin * c + cos * s, cos * c - sin * s);
            let t = (at.x * ahead.1 - at.z * ahead.0) * close;
            let angle = if t.abs() < 0.05 && at.x * ahead.0 + at.z * ahead.1 > 0. {
                let q = t * t;
                let arc = 1. + q * (1. / 6. + q * (3. / 40. + q * (5. / 112. + q * (35. / 1152.))));
                phase + spin + t * arc
            } else {
                at.x.atan2(at.z)
            };
            let (depth, normal) = thread.depth(at, close, angle, self.end);
            if depth - p.worn > -near && p.worn < 0.3 * thread.pitch {
                pile.touch(i, zero + out * at, out * normal, depth, out * p.held);
            } else {
                pile.points[i].leave();
            }
        }
    }
    fn finish(&mut self, two: &Two) {
        let back = M3::from_quat(two.from.turn).transpose();
        // A tooth is one long helix, and the metal beside a place holds it. So
        // what counts is the load at the place where the average newton sits.
        // Past the strength all of it flows, and bears less for it.
        let (mut sum, mut square, mut worn) = (0., 0., 0.);
        for t in &self.pile.touches {
            let push = t.force.dot(t.normal);
            sum += push;
            square += push * push;
            worn += push * self.pile.points[t.point].worn;
        }
        let bears = square / sum.max(f64::MIN_POSITIVE);
        let gone = 0.3 * self.thread.pitch;
        let most = self.strip * (1. - worn / sum.max(f64::MIN_POSITIVE) / gone);
        let flows = (1. - most / bears).max(0.) / self.pile.stiff;
        let flows = if flows.is_finite() { flows } else { 0. };
        self.pile.finish(|v| back * v, |_, push| push * flows);
    }
}

/// Points of `on` that press on a face of `from`: flat, a hollow cone, or a
/// round peg that stands up from it.
pub struct Face {
    /// Middle of the hole on the face and the way out of it, in the axes of `from`.
    pub at: V,
    pub up: V,
    /// Radius at which the ring lies on the cone at that height.
    pub radius: f64,
    /// Sine and cosine of the angle between the axis and the face: a flat one
    /// has 1 and 0, a 60 degree cone 1/2 and 0.87, a peg 0 and -1.
    pub cone: (f64, f64),
    pub pile: Pile,
    /// Heights between which there is a face.
    pub tall: [f64; 2],
    /// Friction as long as the bolt is elastic, and the link of its shank.
    pub rub: f64,
    pub shank: Option<usize>,
}
/// Friction under the nut over what it was in the elastic range, by the share
/// of the plastic strain at which the bolt breaks. An oiled seat without
/// plating begins to gall, while the thread keeps its friction (Ohashi and
/// Ishimura 1984, figure 4: M10x1.5 of class 8.8 turned until it broke, with
/// the torque in the thread and under the nut measured apart).
pub fn galls(spent: f64) -> f64 {
    const SEEN: [(f64, f64); 8] = [
        (0., 1.),
        (0.16, 1.03),
        (0.27, 1.08),
        (0.38, 1.16),
        (0.59, 1.27),
        (0.70, 1.49),
        (0.79, 1.86),
        (0.92, 1.65),
    ];
    let k = SEEN.partition_point(|s| s.0 <= spent);
    if k == SEEN.len() {
        return SEEN[k - 1].1;
    }
    if k == 0 {
        return 1.;
    }
    let ((a, x), (b, y)) = (SEEN[k - 1], SEEN[k]);
    x + (y - x) * (spent - a) / (b - a)
}
impl Face {
    fn find(&mut self, two: &Two) {
        let near = two.near() + two.pushed();
        self.pile.clear();
        let up = two.from.turn * self.up;
        let middle = two.from.place(self.at) + up * two.lift;
        let out = M3::from_quat(two.from.turn);
        let own = M3::from_quat(two.on.turn);
        let (sin, cos) = self.cone;
        for i in 0..self.pile.points.len() {
            let p = self.pile.points[i];
            let at = two.on.at + own * p.at;
            let away = at - middle;
            let y = up.dot(away);
            let (depth, normal) = if cos == 0. {
                (-y, up)
            } else {
                let side = away - up * y;
                let r = side.length();
                (
                    (r - self.radius) * cos - y * sin,
                    up * sin - side * (cos / r),
                )
            };
            if depth - p.worn > -near && (self.tall[0]..=self.tall[1]).contains(&y) {
                self.pile.touch(i, at, normal, depth, out * p.held);
            } else {
                self.pile.points[i].leave();
            }
        }
    }
    fn finish(&mut self, two: &Two) {
        let back = M3::from_quat(two.from.turn).transpose();
        self.pile.finish(|v| back * v, |_, _| 0.);
    }
}

/// A round piece that stands up along Y: a pipe, a neighbouring nut, a flange.
#[derive(Clone, Copy, Debug)]
pub struct Post {
    /// Middle of its upper face, in the axes of the body it stands on.
    pub top: V,
    pub radius: f64,
    /// From there down.
    pub tall: f64,
}
/// Points of a tool, `on`, that run into what stands on `from`.
pub struct Posts {
    pub posts: Vec<Post>,
    pub pile: Pile,
}
impl Posts {
    /// Depth in a post, and the shortest way out.
    fn depth(post: &Post, at: V) -> (f64, V) {
        let away = at - post.top;
        let r = away.x.hypot(away.z);
        let side = if r > 0. {
            V::new(away.x, 0., away.z) / r
        } else {
            V::X
        };
        let ends = [
            (post.radius - r, side),
            (-away.y, V::Y),
            (post.tall + away.y, V::NEG_Y),
        ];
        let least = ends.into_iter().min_by(|a, b| a.0.total_cmp(&b.0));
        least.expect("a post has three faces")
    }
    fn find(&mut self, two: &Two) {
        let near = two.near();
        self.pile.clear();
        for i in 0..self.pile.points.len() {
            let p = self.pile.points[i];
            let at = two.on.place(p.at);
            let own = two.from.own(at);
            let deepest = (self.posts.iter())
                .map(|post| Self::depth(post, own))
                .max_by(|a, b| a.0.total_cmp(&b.0));
            match deepest {
                Some((depth, normal)) if depth > -near => {
                    let held = two.from.turn * p.held;
                    self.pile.touch(i, at, two.from.turn * normal, depth, held);
                }
                _ => self.pile.points[i].leave(),
            }
        }
    }
    fn finish(&mut self, two: &Two) {
        let back = two.from.turn.conjugate();
        self.pile.finish(|v| back * v, |_, _| 0.);
    }
}

/// A spring in this step: force about the fixed point at the start, and stiffness.
#[derive(Clone, Copy, Debug, Default)]
struct Spring {
    force: Six,
    stiff: Mat6,
}
impl Spring {
    /// `away` from rest at `place`, held by `stiff` there. All in the axes of
    /// the cluster.
    fn new(stiff: &Mat6, place: V, away: &Six) -> Self {
        let pull = crate::bolts::part::times(stiff, away).map(|x| -x);
        Self {
            force: moved(&pull, place),
            stiff: carried(stiff, place),
        }
    }
    fn at(&self, twist: &Six, h: f64) -> Six {
        let more = crate::bolts::part::times(&self.stiff, twist);
        std::array::from_fn(|i| self.force[i] - h * more[i])
    }
}

/// The bolt from its head in `from` to the threaded end `on`.
pub struct Shank {
    /// Where the end is when nothing pulls, in the axes of `from`. The bolt
    /// runs along its Y.
    pub end: V,
    /// Force and moment there per displacement and turn there.
    pub stiff: Mat6,
    /// Stretch and twist that stay.
    pub set: [f64; 2],
    pub metal: Option<Metal>,
    /// Displacement and turn now, in the axes of `from`.
    pub away: Six,
    spring: Spring,
}
impl Shank {
    pub fn new(stiff: Mat6, metal: Option<Metal>) -> Self {
        Self {
            end: V::ZERO,
            stiff,
            set: [0.; 2],
            metal,
            away: [0.; 6],
            spring: Spring::default(),
        }
    }
    fn look(&mut self, on: &Part, from: &Part) {
        let back = from.turn.conjugate();
        self.away = six(
            from.own(on.at) - self.end,
            (back * on.turn).to_scaled_axis(),
        );
        self.away[1] -= self.set[0];
        self.away[4] -= self.set[1];
    }
    fn find(&mut self, two: &Two) {
        self.look(two.on, two.from);
        let turn = two.from.turn;
        let away = six(turn * first(&self.away), turn * last(&self.away));
        self.spring = Spring::new(&turned(&self.stiff, turn), two.on.at, &away);
    }
    /// The shank gives way where tension and twist together are too much.
    fn finish(&mut self, two: &Two) {
        self.look(two.on, two.from);
        let [tension, torque] = [self.tension(), self.twisting()];
        let Some(metal) = &mut self.metal else { return };
        if metal.broken() {
            self.stiff = [[0.; 6]; 6];
            return;
        }
        let over = 1. - metal.strength() / metal.stress(tension, torque);
        if over > 0. {
            let stretch = over * tension / self.stiff[1][1];
            self.set[0] += stretch;
            self.set[1] += over * torque / self.stiff[4][4];
            metal.strain += stretch.abs() / metal.length;
            self.look(two.on, two.from);
        }
    }
    /// Pull in the shank, N.
    pub fn tension(&self) -> f64 {
        self.stiff[1][1] * self.away[1]
    }
    /// Torque in the shank, N m.
    pub fn twisting(&self) -> f64 {
        self.stiff[4][4] * self.away[4]
    }
    /// Force across the shank along X of `from`, N.
    pub fn side(&self) -> f64 {
        (0..6).map(|i| self.stiff[0][i] * self.away[i]).sum()
    }
    fn energy(&self) -> f64 {
        let pull = crate::bolts::part::times(&self.stiff, &self.away);
        0.5 * (0..6).map(|r| self.away[r] * pull[r]).sum::<f64>()
    }
}
/// What the free thread of a bolt bears.
#[derive(Clone, Copy, Debug)]
pub struct Metal {
    /// Section that bears tension, its length, yield and breaking stress.
    pub area: f64,
    pub length: f64,
    pub yields: f64,
    pub breaks: f64,
    /// Plastic strain so far, and where it ends.
    pub strain: f64,
    pub limit: f64,
}
impl Metal {
    pub fn broken(&self) -> bool {
        self.strain >= self.limit
    }
    /// Share of the strain at which it breaks.
    pub fn spent(&self) -> f64 {
        self.strain / self.limit
    }
    pub fn strength(&self) -> f64 {
        self.yields + (self.breaks - self.yields) * (1. - (-self.strain / 0.02).exp())
    }
    /// Twisting moment that makes the whole section flow, per shear stress.
    fn twist_section(&self) -> f64 {
        let d = (4. * self.area / PI).sqrt();
        PI / 12. * d.powi(3)
    }
    pub fn stress(&self, tension: f64, torque: f64) -> f64 {
        (tension / self.area).hypot(3f64.sqrt() * torque / self.twist_section())
    }
}

/// A nut that stands still on its thread. The whole bolt with it is one spring
/// between `from`, where its head is, and the plate `on`, and it can only pull.
#[derive(Clone, Debug, Default)]
pub struct Still {
    /// Middle of the hole, in the axes of the plate.
    pub grip: V,
    /// Force and moment on the plate there when the hole is at `at`, which has
    /// place and turn, all in the axes of `from`.
    pub force: Six,
    pub at: Six,
    pub stiff: Mat6,
    /// Side force and torque that the seat bears for each newton of pull.
    pub holds: [f64; 2],
    /// Pull and torque in the bolt now, and the share of the side force that
    /// the seat bears.
    pub pull: f64,
    pub twist: f64,
    pub share: f64,
    /// For the step: force at its start, the frame, and the spring as a whole.
    trial: Six,
    turn: Q,
    place: V,
    whole: Spring,
    /// Stiffness with rows 0, 1, 2, 4 zeroed (no pull, no friction), cached per step.
    bare: Option<Box<(Mat6, bool)>>,
    held: [f64; 2],
}
impl Still {
    /// Where the hole of a plate `on` is, in the axes of `from`.
    pub(crate) fn place(on: &Part, from: &Part, grip: V, lift: f64) -> Six {
        let turn = (from.turn.conjugate() * on.turn).to_scaled_axis();
        six(from.own(on.place(grip)) + V::Y * lift, turn)
    }
    fn find(&mut self, two: &Two) {
        let now = Self::place(two.on, two.from, self.grip, two.lift);
        let away: Six = std::array::from_fn(|i| now[i] - self.at[i]);
        let more = crate::bolts::part::times(&self.stiff, &away);
        self.trial = std::array::from_fn(|i| self.force[i] - more[i]);
        self.turn = two.from.turn;
        self.place = two.on.place(self.grip);
        let whole = Spring {
            force: moved(&self.out(&self.trial), self.place),
            stiff: carried(&turned(&self.stiff, self.turn), self.place),
        };
        self.whole = whole;
        if let Some(bare) = &mut self.bare {
            bare.1 = false;
        }
        self.held = self.holds.map(|x| x * self.pull);
    }
    /// From the axes of `from` to those of the cluster.
    fn out(&self, force: &Six) -> Six {
        six(self.turn * first(force), self.turn * last(force))
    }
    fn pull<const SLOPES: bool>(&mut self, twist: &Six, hold: bool, h: f64) -> (Six, Mat6) {
        let back = self.turn.conjugate();
        let v = six(back * speed_at(twist, self.place), back * last(twist));
        let more = crate::bolts::part::times(&self.stiff, &v);
        let mut force: Six = std::array::from_fn(|i| self.trial[i] - h * more[i]);
        self.pull = (-force[1]).max(0.);
        self.twist = -force[4];
        let most = if hold {
            self.held
        } else {
            self.holds.map(|x| x * self.pull)
        };
        // What the seat bears to the side and about the bolt grows with the
        // pull, so nothing jumps when the plate comes loose.
        let side = [force[0].hypot(force[2]), force[4].abs()];
        let share: [f64; 2] = std::array::from_fn(|i| {
            if side[i] > most[i] {
                most[i] / side[i]
            } else {
                1.
            }
        });
        self.share = share[0];
        if self.pull > 0. && share == [1.; 2] {
            return (
                self.whole.at(twist, h),
                if SLOPES {
                    self.whole.stiff
                } else {
                    [[0.; 6]; 6]
                },
            );
        }
        if self.pull <= 0. {
            force[1] = 0.;
        }
        if !SLOPES {
            for (k, rows) in [(0, &[0, 2][..]), (1, &[4])] {
                if share[k] < 1. {
                    rows.iter().for_each(|&i| force[i] *= share[k]);
                }
            }
            self.twist = -force[4];
            return (moved(&self.out(&force), self.place), [[0.; 6]; 6]);
        }
        if self.pull <= 0. && share == [0.; 2] {
            for i in [0, 2, 4] {
                force[i] = 0.;
            }
            self.twist = 0.;
            let slot = self
                .bare
                .get_or_insert_with(|| Box::new(([[0.; 6]; 6], false)));
            if !slot.1 {
                let mut bare = self.stiff;
                for i in [0, 1, 2, 4] {
                    bare[i] = [0.; 6];
                }
                slot.0 = carried(&turned(&bare, self.turn), self.place);
                slot.1 = true;
            }
            let stiff = slot.0;
            return (moved(&self.out(&force), self.place), stiff);
        }
        let mut stiff = self.stiff;
        if self.pull <= 0. {
            stiff[1] = [0.; 6];
        }
        // Where the seat slides, the force only turns with the way it slides, and
        // a limit that follows the pull makes it follow the pull too.
        for (k, rows) in [(0, &[0, 2][..]), (1, &[4])] {
            if share[k] >= 1. {
                continue;
            }
            let follows = if hold || self.pull <= 0. {
                0.
            } else {
                self.holds[k]
            };
            let way = [0, 1, 2, 3, 4, 5].map(|i: usize| force[i] / side[k]);
            for s in 0..6 {
                let along: f64 = rows.iter().map(|&i| way[i] * stiff[i][s]).sum();
                for &i in rows {
                    stiff[i][s] = share[k] * (stiff[i][s] - way[i] * along)
                        - way[i] * follows * self.stiff[1][s];
                }
            }
            rows.iter().for_each(|&i| force[i] *= share[k]);
        }
        self.twist = -force[4];
        let stiff = carried(&turned(&stiff, self.turn), self.place);
        (moved(&self.out(&force), self.place), stiff)
    }
    /// The seat bears what the pull allows.
    fn limit(&mut self) {
        self.held = self.holds.map(|x| x * self.pull);
    }
}

/// A hand, a robot or a weld that holds a place on `on` with some give and no
/// more than some force.
pub struct Hold {
    /// The place, in the axes of `on`.
    pub grip: V,
    /// Where `from` wants it and how turned, in the axes of `from`.
    pub at: V,
    pub turn: Q,
    /// Along the axes of `from`, N/m.
    pub stiff: V,
    /// About the Y of `on` and across it, N m/rad.
    pub twist: [f64; 2],
    /// Largest force and torque.
    pub most: [f64; 2],
    /// It looks this far ahead, s, and so slows down what swings on it.
    pub damps: f64,
    /// Force and moment on `on` at the place, after the last step.
    pub gives: Six,
    place: V,
    /// How far off, and the stiffness, in the axes of the cluster.
    away: Six,
    now: Mat6,
}
impl Hold {
    pub fn new(at: V, turn: Q, stiff: V, twist: [f64; 2]) -> Self {
        Self {
            grip: V::ZERO,
            at,
            turn,
            stiff,
            twist,
            most: [f64::INFINITY; 2],
            damps: 0.,
            gives: [0.; 6],
            place: V::ZERO,
            away: [0.; 6],
            now: [[0.; 6]; 6],
        }
    }
    /// How far `turn` leans and turns away from the goal, as one vector. The
    /// two are taken apart because a nut may turn freely between fingers.
    pub fn error(goal: Q, turn: Q) -> V {
        let lean = Q::from_rotation_arc(goal * V::Y, turn * V::Y);
        let mut spin = turn * (lean * goal).conjugate();
        if spin.w < 0. {
            spin = -spin;
        }
        lean.to_scaled_axis() + spin.to_scaled_axis()
    }
    fn find(&mut self, two: &Two) {
        self.place = two.on.place(self.grip);
        let turn = two.from.turn;
        self.away = six(
            self.place - two.from.place(self.at),
            Self::error(turn * self.turn, two.on.turn),
        );
        let axis = two.on.turn * V::Y;
        let along = M3::from_quat(turn);
        let hard = along * M3::from_diagonal(self.stiff) * along.transpose();
        for r in 0..3 {
            for s in 0..3 {
                self.now[r][s] = hard.col(s)[r];
                let own = if r == s { self.twist[1] } else { 0. };
                self.now[r + 3][s + 3] = own + (self.twist[0] - self.twist[1]) * axis[r] * axis[s];
            }
        }
    }
    fn pull<const SLOPES: bool>(&mut self, twist: &Six, h: f64) -> (Six, Mat6) {
        let v = six(speed_at(twist, self.place), last(twist));
        let ahead = h + self.damps;
        let end: Six = std::array::from_fn(|i| self.away[i] + ahead * v[i]);
        let mut pull = crate::bolts::part::times(&self.now, &end).map(|x| -x);
        if !SLOPES {
            for (from, most) in [(0, self.most[0]), (3, self.most[1])] {
                let size = (0..3).map(|i| pull[from + i].powi(2)).sum::<f64>().sqrt();
                if size > most {
                    let scale = most / size;
                    (0..3).for_each(|i| pull[from + i] *= scale);
                }
            }
            self.gives = pull;
            return (moved(&pull, self.place), [[0.; 6]; 6]);
        }
        // Per way in this step, and it answers to more than that.
        let mut slope = self.now.map(|row| row.map(|x| x * ahead / h));
        // No more than the hand can do. Past that the force only turns with
        // the way that it pulls.
        for (from, most) in [(0, self.most[0]), (3, self.most[1])] {
            let size = (0..3).map(|i| pull[from + i].powi(2)).sum::<f64>().sqrt();
            if size <= most {
                continue;
            }
            let way: [f64; 3] = std::array::from_fn(|i| pull[from + i] / size);
            for s in 0..3 {
                let along: f64 = (0..3).map(|r| way[r] * slope[from + r][from + s]).sum();
                for r in 0..3 {
                    slope[from + r][from + s] =
                        (slope[from + r][from + s] - way[r] * along) * most / size;
                }
            }
            (0..3).for_each(|i| pull[from + i] = way[i] * most);
        }
        self.gives = pull;
        (moved(&pull, self.place), carried(&slope, self.place))
    }
}

/// Fingers or a motor in `from` that turn `on` about its Y, or a hand that
/// pushes one place of it.
pub struct Turn {
    /// Wanted, rad/s or m/s, and the most torque or force for it, N m or N.
    pub speed: f64,
    pub most: f64,
    /// Torque or force after the last step.
    pub gives: f64,
    /// Where a hand pushes and which way, in the axes of `on`.
    pub at: Option<(V, V)>,
    /// What one newton of it does about the fixed point.
    row: Six,
}
impl Turn {
    /// Full torque from this far off the wanted speed, rad/s or m/s.
    pub(crate) const SOFT: f64 = 0.05;
    pub fn new(speed: f64, most: f64) -> Self {
        Self {
            speed,
            most,
            gives: 0.,
            at: None,
            row: [0.; 6],
        }
    }
    pub fn push(at: V, way: V) -> Self {
        Self {
            at: Some((at, way)),
            ..Self::new(0., 0.)
        }
    }
    fn find(&mut self, on: &Part) {
        self.row = match self.at {
            None => six(V::ZERO, on.turn * V::Y),
            Some((at, way)) => moved(&six(on.turn * way, V::ZERO), on.place(at)),
        };
    }
    fn pull<const SLOPES: bool>(&mut self, twist: &Six) -> (Six, Mat6) {
        let now: f64 = (0..6).map(|i| self.row[i] * twist[i]).sum();
        let pull = self.most / Self::SOFT * (self.speed - now);
        self.gives = pull.clamp(-self.most, self.most);
        let slope = if SLOPES && pull.abs() < self.most {
            let hard = self.most / Self::SOFT;
            self.row.map(|a| self.row.map(|b| a * b * hard))
        } else {
            [[0.; 6]; 6]
        };
        (self.row.map(|x| x * self.gives), slope)
    }
}

impl Law {
    pub(crate) fn find(&mut self, two: &Two) {
        match self {
            Law::Thread(l) => l.find(two),
            Law::Face(l) => l.find(two),
            Law::Shank(l) => l.find(two),
            Law::Hold(l) => l.find(two),
            Law::Turn(l) => l.find(two.on),
            Law::Still(l) => l.find(two),
            Law::Bed(l) => l.find(two),
            Law::Hex(l) => l.find(two),
            Law::Dogs(l) => l.find(two),
            Law::Posts(l) => l.find(two),
        }
    }
    /// Active contacts that entered the inner loop of the last `pull`.
    pub(crate) fn active(&self) -> usize {
        match self {
            Law::Thread(l) => l.pile.active(),
            Law::Face(l) => l.pile.active(),
            Law::Hex(l) => l.pile.active(),
            Law::Posts(l) => l.pile.active(),
            Law::Bed(l) => l.pieces.len(),
            _ => 0,
        }
    }
    /// No point can touch in this step, so force and slope are both zero.
    pub(crate) fn is_empty(&self) -> bool {
        match self {
            Law::Thread(l) => l.pile.touches.is_empty(),
            Law::Face(l) => l.pile.touches.is_empty(),
            Law::Hex(l) => l.pile.touches.is_empty(),
            Law::Posts(l) => l.pile.touches.is_empty(),
            _ => false,
        }
    }
    /// Force on `on` about the fixed point when it moves against `from` with
    /// `twist`, and how much less it gets, N per metre and turn.
    pub(crate) fn pull<const SLOPES: bool>(
        &mut self,
        twist: &Six,
        bends: &[Six],
        hold: bool,
        h: f64,
    ) -> (Six, Mat6) {
        match self {
            Law::Thread(l) => l.pile.pull::<SLOPES, _>(Steel, twist, hold, h),
            Law::Face(l) => l.pile.pull::<SLOPES, _>(Steel, twist, hold, h),
            Law::Shank(l) => (
                l.spring.at(twist, h),
                if SLOPES { l.spring.stiff } else { [[0.; 6]; 6] },
            ),
            Law::Hold(l) => l.pull::<SLOPES>(twist, h),
            Law::Turn(l) => {
                let (force, slope) = l.pull::<SLOPES>(twist);
                // Per speed, not per way.
                (
                    force,
                    if SLOPES {
                        slope.map(|row| row.map(|x| x / h))
                    } else {
                        slope
                    },
                )
            }
            Law::Still(l) => l.pull::<SLOPES>(twist, hold, h),
            Law::Bed(l) => l.pull::<SLOPES>(twist, bends, h),
            Law::Hex(l) => l.pull::<SLOPES>(twist, hold, h),
            Law::Dogs(l) => l.pull::<SLOPES>(twist, h),
            Law::Posts(l) => l.pile.pull::<SLOPES, _>(Steel, twist, hold, h),
        }
    }
    /// Limits of friction from the balance that was just found.
    /// See [`Pile::limit`].
    pub(crate) fn limit(&mut self) -> [f64; 2] {
        match self {
            Law::Thread(l) => return l.pile.limit(),
            Law::Face(l) => return l.pile.limit(),
            Law::Hex(l) => return l.pile.limit(),
            Law::Posts(l) => return l.pile.limit(),
            Law::Still(l) => l.limit(),
            _ => {}
        }
        [0.; 2]
    }
    /// After the bodies have moved.
    pub(crate) fn finish(&mut self, two: &Two) {
        match self {
            Law::Thread(l) => l.finish(two),
            Law::Face(l) => l.finish(two),
            Law::Shank(l) => l.finish(two),
            Law::Bed(l) => l.finish(two),
            Law::Hex(l) => l.finish(two),
            Law::Dogs(l) => l.finish(two),
            Law::Posts(l) => l.finish(two),
            _ => {}
        }
    }
    pub(crate) fn energy(&self) -> f64 {
        match self {
            Law::Thread(l) => l.pile.energy(),
            Law::Face(l) => l.pile.energy(),
            Law::Shank(l) => l.energy(),
            Law::Hex(l) => l.pile.energy(),
            Law::Posts(l) => l.pile.energy(),
            _ => 0.,
        }
    }
}
