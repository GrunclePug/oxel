//! The cheap form of a tight joint: a few numbers instead of contacts. It
//! knows when it must go back, and how fast it works loose while parts slip.
use crate::bolts::cluster::Cluster;
use crate::bolts::contact::squeezed;
use crate::bolts::joint::{Bolt, Joint};
use crate::bolts::stand::Stand;
use crate::bolts::thread::FLANK;
use glam::{DQuat as Q, DVec3 as V};
use std::f64::consts::TAU;

/// One tight bolt. No body, no contacts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clamp {
    /// Pull in the bolt without a load, N, and torque left in the shank, N m.
    pub pull: f64,
    pub twist: f64,
    /// Turn of the nut on the bolt since it was put on, rad.
    pub turn: f64,
    pub kind: u32,
}
/// What all bolts of a kind share.
#[derive(Clone, Debug)]
pub struct Kind {
    pub joint: Joint,
    /// Stiffness of bolt and parts along the bolt, together and the bolt's share.
    pub stiff: f64,
    pub share: f64,
    /// Friction between the parts, and the pull at which the bolt yields.
    pub rub: f64,
    pub yields: f64,
    /// Travel at which the nut slips, m per N of pull, and the turn in a half
    /// cycle, rad per N of pull, at `TRAVELS` times it, for a light and a
    /// heavy pull. The contacts made it.
    reach: f64,
    turns: [(f64, [f64; TRAVELS.len()]); 2],
}
const TRAVELS: [f64; 9] = [0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1., 1.3];

/// What a load does to a tight joint.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Holds,
    Slips,
    Opens,
    Yields,
}

impl Kind {
    /// A kind that holds, yields and wakes, but does not work loose on its own.
    pub fn plain(joint: Joint, rub: f64) -> Self {
        let shank = joint.shank();
        let (bolt, parts) = (shank.stiff[1][1], joint.plates());
        // Bolt and nut twist the shank by the thread's share of the torque.
        let [climb, thread, _] = joint.arms();
        let metal = shank.metal.expect("a joint knows its steel");
        Self {
            joint,
            stiff: 1. / (1. / bolt + 1. / parts),
            share: bolt / (bolt + parts),
            rub,
            yields: metal.yields / metal.stress(1., climb + thread),
            reach: 1.,
            turns: [(0., [0.; TRAVELS.len()]), (1., [0.; TRAVELS.len()])],
        }
    }
    /// Lets the contacts write the table of loosening. Takes a second or two,
    /// so do it before the game, once for each kind.
    pub fn new(joint: Joint, rub: f64) -> Self {
        let s = joint.shank().stiff;
        let free = s[0][0] - s[0][5] * s[0][5] / s[5][5];
        let reach = joint.rub[1] / free;
        let turns = [0.1, 0.4].map(|part| {
            let pull = part * joint.area() * joint.steel[0];
            let table = TRAVELS.map(|x| {
                let mut s = Stand::tight(&joint, pull);
                for _ in 0..3 {
                    s.cycle(x * reach * pull);
                }
                let f = s.tension();
                s.cycle(x * reach * f).turn.max(0.) / f
            });
            (pull, table)
        });
        Self {
            reach,
            turns,
            ..Self::plain(joint, rub)
        }
    }
    /// Turn in a half cycle, rad, when the parts slide to one side by `far`
    /// under this pull.
    fn slides(&self, pull: f64, far: f64) -> f64 {
        let x = far / (self.reach * pull);
        let [(light, a), (heavy, b)] = &self.turns;
        let part = ((pull - light) / (heavy - light)).clamp(0., 1.);
        pull * (look(a, x) * (1. - part) + look(b, x) * part)
    }
}
/// Between the entries of a table, nothing below it and the last one above.
fn look(turns: &[f64; TRAVELS.len()], x: f64) -> f64 {
    let k = TRAVELS.partition_point(|t| *t < x);
    if k == 0 {
        return 0.;
    }
    if k == TRAVELS.len() {
        return turns[k - 1];
    }
    let part = (x - TRAVELS[k - 1]) / (TRAVELS[k] - TRAVELS[k - 1]);
    turns[k - 1] + part * (turns[k] - turns[k - 1])
}

impl Clamp {
    /// Takes the place of contacts that stand still.
    pub fn rest(all: &Cluster, bolt: &Bolt, turn: f64, kind: u32) -> Self {
        let shank = all.shank(bolt);
        Self {
            pull: shank.tension(),
            twist: shank.twisting(),
            turn,
            kind,
        }
    }
    /// A load along the bolt that pulls the parts away from each other, and
    /// one across it. Both come from the weld between the parts.
    #[inline]
    pub fn check(&self, kind: &Kind, along: f64, across: f64) -> State {
        let clamp = self.pull - (1. - kind.share) * along;
        if clamp <= 0. {
            State::Opens
        } else if across > kind.rub * clamp {
            State::Slips
        } else if self.pull + kind.share * along > kind.yields {
            State::Yields
        } else {
            State::Holds
        }
    }
    /// Torque on the nut that moves it back.
    pub fn undoes_at(&self, kind: &Kind) -> f64 {
        self.pull * kind.joint.undoes()
    }
    /// Torque on the nut that moves it on. The twist that is left in the shank
    /// does not matter, since it was the thread's share of the same torque.
    pub fn goes_on_at(&self, kind: &Kind) -> f64 {
        self.pull * kind.joint.arms().iter().sum::<f64>()
    }
    /// The parts slid to one side by `far` from the middle. Returns the turn.
    pub fn slide(&mut self, kind: &Kind, far: f64) -> f64 {
        let turn = kind.slides(self.pull, far);
        self.turn += turn;
        let lead = kind.joint.size.cut().lead.abs();
        self.pull = (self.pull - turn / TAU * lead * kind.stiff).max(0.);
        turn
    }
    /// Contacts again, with this pull and this twist already in them. The bolt
    /// is one that [`Cluster::bolt`] has just made, and nothing moves.
    pub fn wake(&self, joint: &Joint, all: &mut Cluster, bolt: &Bolt) {
        let base = all.links[bolt.shank].from;
        let plate = all.links[bolt.seat].from;
        let lift = all.lift(bolt.seat);
        let (base, plate) = (all.parts[base], all.parts[plate]);
        let shank = all.shank(bolt);
        let end = shank.end + V::Y * (shank.set[0] + self.pull / shank.stiff[1][1]);
        let twist = shank.set[1] + self.twist / shank.stiff[4][4];
        let tip = &mut all.parts[bolt.tip];
        tip.at = base.place(end);
        tip.turn = base.turn * Q::from_rotation_y(twist);

        // The nut lies as deep in its seat as the pull presses it.
        let (sin, _) = joint.slant();
        let deep = squeezed(self.pull * sin / joint.plates()) / sin;
        let face = base.own(plate.place(all.seat(bolt).at)).y + lift;
        let at = V::new(end.x, face + 0.5 * joint.height - deep, end.z);

        // And on the lower flanks of the bolt's teeth. Turn it until they press
        // it down with the pull. All in the frame of the base.
        let engaged = all.thread(bolt);
        let t = engaged.thread;
        let own = |angle: f64, i: usize| {
            let p = at + Q::from_rotation_y(angle) * engaged.pile.points[i].at;
            let q = Q::from_rotation_y(-twist) * (p - end) - V::Y * engaged.root;
            let near = 1. / q.x.hypot(q.z);
            let (depth, n) = t.depth(q, near, q.x.atan2(q.z), engaged.end);
            (q, depth, n)
        };
        let mut angle = TAU * (at.y - end.y - engaged.root) / t.lead + twist;
        // Midway between both flanks. A quarter of the play is enough to tell
        // which points bear.
        let gap = (t.nut_middle - t.middle) * FLANK;
        angle -= TAU * 1.05 * gap / t.lead;
        let bears: Vec<usize> = (0..engaged.pile.points.len())
            .filter(|i| own(angle, *i).2.y < 0.)
            .collect();
        let (mut load, mut grip) = (0., 0.);
        for _ in 0..8 {
            // Load and friction of each point from the balance along the bolt
            // and about it, all points alike.
            let (mut a, mut depth) = ([0.; 4], 0.);
            for i in &bears {
                let (q, d, n) = own(angle, *i);
                let along = slope(q, n);
                a[0] += n.y;
                a[1] += along.y;
                a[2] += q.cross(n).y;
                a[3] += q.cross(along).y;
                depth += d / bears.len() as f64;
            }
            let whole = a[0] * a[3] - a[1] * a[2];
            load = (-self.pull * a[3] + self.twist * a[1]) / whole;
            grip = (-self.twist * a[0] + self.pull * a[2]) / whole;
            // Depth grows by lead / turn times the slope of the normal.
            let n = own(angle, bears[0]).2;
            angle -= (squeezed(load / engaged.pile.stiff) - depth) * TAU / (t.lead * n.y.abs());
        }
        let held: Vec<_> = bears
            .iter()
            .map(|i| {
                let (q, _, n) = own(angle, *i);
                (*i, slope(q, n) * grip)
            })
            .collect();
        for p in &mut all.thread_mut(bolt).pile.points {
            p.leave();
        }
        for (i, held) in held {
            let p = &mut all.thread_mut(bolt).pile.points[i];
            (p.load, p.held) = (load, held);
        }

        let nut = &mut all.parts[bolt.nut];
        nut.at = base.place(at);
        nut.turn = base.turn * Q::from_rotation_y(angle);
        let nut = *nut;
        // Where the nut presses on the seat, in the axes of the plate.
        let seat = all.seat_mut(bolt);
        let middle = seat.at;
        let around: f64 = seat.pile.points.iter().map(|p| p.at.x.hypot(p.at.z)).sum();
        let count = seat.pile.points.len() as f64;
        for p in &mut seat.pile.points {
            let q = plate.own(nut.place(p.at)) - middle;
            let along = V::new(q.z, 0., -q.x).normalize();
            (p.load, p.held) = (self.pull / (sin * count), along * (self.twist / around));
        }
        // Everything stands still against the base.
        let still = base.twist();
        for i in [bolt.nut, bolt.tip] {
            let p = &mut all.parts[i];
            let (v, w) = (
                crate::bolts::part::first(&still),
                crate::bolts::part::last(&still),
            );
            p.set(v + w.cross(p.at), w);
        }
    }
}
/// Direction on the flank that climbs along the helix.
fn slope(at: V, n: V) -> V {
    let around = V::new(at.z, 0., -at.x);
    (around - n * n.dot(around)).normalize()
}
