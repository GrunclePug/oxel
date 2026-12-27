//! Things that bend, break and come apart. `kinds.rs` says of which rods such a thing is
//! made and what ties them to each other. Its model is one mesh all the same: here each
//! corner of that finds the rod to which it belongs, and each rod its place among the bodies.
use super::{
    Rules, Stood,
    kinds::{Hold, Kind},
    model::{Level, Mesh},
};
use glam::{DQuat, DVec3, dvec3};
use oxel_bodies::{Bodies, Foot, Joint, Pose, Rod, Section, Stuff};
use oxel_ground::{Domain, Location, systems::Slot};
use std::collections::BTreeMap;

/// One rod of a thing. One that goes below the ground stands in it.
#[derive(Clone, Copy, Debug)]
pub struct Member {
    /// Its lower and its upper end in the axes of the file, m. They give its line. How long
    /// it is comes from the model.
    pub ends: [DVec3; 2],
    pub section: Section,
    pub stuff: Stuff,
}
/// Where two of them hold on to each other.
#[derive(Clone, Copy, Debug)]
pub struct Knot {
    pub members: [usize; 2],
    pub at: DVec3,
    /// N above which it lets go.
    pub bears: f64,
    /// N m with which it rubs when one turns against the other.
    pub rubs: f64,
}
#[derive(Clone, Debug)]
pub struct Frame {
    pub members: Vec<Member>,
    pub knots: Vec<Knot>,
    /// Pitch along local X when copies stand side by side and their rods reach into
    /// neighbouring bays, m. Neighbours then take alternate collision lanes.
    pub pitch: Option<f64>,
}

/// To whom a corner of the model belongs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Owner {
    pub member: u8,
    /// Where along the rod its piece of the mesh sits, m, if that breaks nowhere: a clamp.
    pub whole: Option<f64>,
}
/// A frame and the model that it carries.
#[derive(Debug)]
pub struct Built {
    pub frame: Frame,
    /// The axes of each rod in those of the file.
    seats: Vec<(DVec3, DQuat)>,
    /// From where to where each goes along its own Y, m.
    pub spans: Vec<[f64; 2]>,
    /// For each corner of the mesh.
    pub owners: Vec<Owner>,
}
/// Rods of things have this in their mark, and below it which thing and which rod of it.
pub const MARK: u32 = 1 << 31;
const MEMBERS: u32 = 16;
/// What the shape of a rod is off by does not say whose a corner is beyond this, m.
const FAR: f64 = 0.05;

fn mark(which: u32, member: usize) -> u32 {
    MARK | (which * MEMBERS) | member as u32
}
/// The thing and the rod of it that a mark speaks of.
pub fn marked(mark: u32) -> Option<(u32, u8)> {
    let own = mark & !MARK;
    (mark & MARK != 0).then_some((own / MEMBERS, (own % MEMBERS) as u8))
}
impl Member {
    fn seat(&self) -> (DVec3, DQuat) {
        let way = (self.ends[1] - self.ends[0]).normalize();
        (self.ends[0], DQuat::from_rotation_arc(DVec3::Y, way))
    }
    /// How far a point in its own axes is from its surface, m.
    fn off(&self, p: DVec3) -> f64 {
        let beyond = (-p.y).max(p.y - self.ends[0].distance(self.ends[1]));
        let [a, b] = self.section.half;
        let aside = if self.section.round {
            (p.x.hypot(p.z) - a).abs()
        } else {
            (p.x.abs() - a).max(0.).hypot((p.z.abs() - b).max(0.))
        };
        aside.hypot(beyond.max(0.))
    }
}
/// The corners of a detail in pieces that hang together. Two at one place are one.
fn loose(mesh: &Mesh, level: &Level) -> Vec<Vec<usize>> {
    let first = level.corners.start as usize;
    let mut up: Vec<usize> = (0..level.corners.len()).collect();
    fn root(up: &mut [usize], mut i: usize) -> usize {
        while up[i] != i {
            up[i] = up[up[i]];
            i = up[i];
        }
        i
    }
    let mut known = BTreeMap::new();
    for (i, own) in up.iter_mut().enumerate() {
        let place = mesh.corners[first + i].position;
        let place = place.map(|v| (f64::from(v) * 1e4).round() as i64);
        *own = *known.entry(place).or_insert(i);
    }
    let own = level.indices.start as usize..level.indices.end as usize;
    for three in mesh.indices[own].as_chunks::<3>().0 {
        for k in [1, 2] {
            let [a, b] = [three[0], three[k]].map(|i| root(&mut up, i as usize));
            up[a] = b;
        }
    }
    let mut pieces = BTreeMap::<usize, Vec<usize>>::new();
    for i in 0..up.len() {
        let root = root(&mut up, i);
        pieces.entry(root).or_default().push(first + i);
    }
    pieces.into_values().collect()
}
impl Built {
    pub fn new(frame: Frame, mesh: &Mesh) -> Self {
        assert!(frame.members.len() <= MEMBERS as usize, "too many rods");
        let seats: Vec<_> = frame.members.iter().map(Member::seat).collect();
        let mut spans = vec![[f64::INFINITY, f64::NEG_INFINITY]; seats.len()];
        let none = Owner {
            member: 0,
            whole: None,
        };
        let mut owners = vec![none; mesh.corners.len()];
        for (n, level) in mesh.levels.iter().enumerate() {
            for piece in loose(mesh, level) {
                let places = |k: usize| {
                    let (at, turn): (DVec3, DQuat) = seats[k];
                    let own = piece.iter().map(|i| mesh.corners[*i].position);
                    own.map(move |p| {
                        turn.inverse() * (dvec3(p[0].into(), p[1].into(), p[2].into()) - at)
                    })
                };
                let off = |k: usize| -> f64 {
                    let member = &frame.members[k];
                    places(k).map(|p| member.off(p).min(FAR)).sum()
                };
                let member = (0..seats.len())
                    .min_by(|a, b| off(*a).total_cmp(&off(*b)))
                    .expect("a frame has rods");
                let [low, high] = places(member)
                    .fold([f64::INFINITY, f64::NEG_INFINITY], |[low, high], p| {
                        [low.min(p.y), high.max(p.y)]
                    });
                let [from, to] = frame.members[member].ends;
                let long = high - low > 0.5 * from.distance(to);
                let own = Owner {
                    member: member as u8,
                    whole: (!long).then_some(0.5 * (low + high)),
                };
                piece.iter().for_each(|i| owners[*i] = own);
                if long && n == 0 {
                    let span: &mut [f64; 2] = &mut spans[member];
                    *span = [span[0].min(low), span[1].max(high)];
                }
            }
        }
        Self {
            frame,
            seats,
            spans,
            owners,
        }
    }
    /// A point of the file in the axes of a rod.
    pub fn on(&self, member: usize, p: DVec3) -> DVec3 {
        let (at, turn) = self.seats[member];
        turn.inverse() * (p - at)
    }
    /// And back.
    pub fn off(&self, member: usize, p: DVec3) -> DVec3 {
        let (at, turn) = self.seats[member];
        at + turn * p
    }
    /// Where the whole thing would be if all of it had gone the way of one rod.
    pub fn whole(&self, member: usize, scale: f64, pose: &Pose) -> (Location, DQuat) {
        let (at, seat) = self.seats[member];
        let turn = (DQuat::from_array(pose.turn) * seat.inverse()).normalize();
        (pose.at.translated((turn * (at * -scale)).to_array()), turn)
    }
    /// Put it there as bodies that sleep.
    pub fn raise(
        &self,
        world: &mut Domain,
        bodies: &Bodies,
        (which, stood): (u32, &Stood),
        rules: &Rules,
    ) -> Vec<Slot> {
        let scale = stood.scale;
        let foot = match stood.hold {
            Hold::Cast([radius, deep]) => Some(Foot {
                radius: radius * scale,
                deep: deep * scale,
            }),
            _ => None,
        };
        let lane = self.frame.pitch.map(|pitch| {
            let axis = stood.turn * DVec3::X;
            let along = DVec3::from_array(stood.at.relative_to(Location::ZERO)).dot(axis);
            (along / (pitch * scale)).round().rem_euclid(3.) as u8
        });
        let one = |(k, member): (usize, &Member)| {
            let (seat, turn) = self.seats[k];
            let mut section = member.section;
            section.half = section.half.map(|v| v * scale);
            section.wall = section.wall.map(|v| v * scale);
            let stuff = Stuff {
                strength: member.stuff.strength * rules.tough,
                ..member.stuff
            };
            let rod = Rod {
                span: self.spans[k].map(|v| v * scale),
                ..Rod::new(stuff, section, 1.)
            };
            let rod = rod
                .marked(mark(which, k))
                .seeded(which * MEMBERS + k as u32);
            let rod = match lane {
                Some(lane) => rod.laned(lane),
                None => rod,
            };
            let turn = (stood.turn * turn).normalize();
            let at = stood.at.translated((stood.turn * seat * scale).to_array());
            let up = turn * DVec3::Y;
            let low = at.translated((up * rod.span[0]).to_array());
            // Where its line comes out of the ground, from its lower end.
            let deep = (0..4).fold(0., |deep, _| {
                let here = low.translated((up * deep).to_array());
                deep + (world.sample(here).height - here.local[1]) / up.y.max(0.3)
            });
            let stands = self.off(k, DVec3::Y * self.spans[k][0]).y < -0.1;
            if stands && deep > 0.1 * scale {
                let rod = Rod { foot, ..rod };
                let top = low.translated((up * deep).to_array());
                bodies.plant(world, rod, top, deep, turn.to_array())
            } else {
                let turn = turn.to_array();
                bodies.lay_rod(world, rod, Pose { at, turn })
            }
        };
        let slots: Vec<Slot> = self.frame.members.iter().enumerate().map(one).collect();
        for knot in &self.frame.knots {
            let [a, b] = knot.members;
            let [on_a, on_b] = [a, b].map(|k| (self.on(k, knot.at) * scale).to_array());
            let joint = Joint::ball(on_a, on_b)
                .rubbing(knot.rubs)
                .breaking(knot.bears * rules.grips, f64::INFINITY);
            bodies.tie(world, slots[a], slots[b], joint);
        }
        slots
    }
}
impl Stood {
    /// What it breaks into, unless something holds all of it.
    pub fn built(&self) -> Option<&'static Built> {
        (self.hold != Hold::Built).then(|| self.kind.built())?
    }
}
impl Kind {
    pub fn is_framed(&self) -> bool {
        self.frame.is_some()
    }
}
