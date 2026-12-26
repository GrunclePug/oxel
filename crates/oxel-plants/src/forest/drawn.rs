//! What a renderer needs of a tree that moved: a mesh that is cut where it broke,
//! and where each of its points goes.
use super::piece::Piece;
use crate::{
    grove::{Name, leaning},
    limbs::WAYS,
    math::*,
    roots::Path,
    shape::{
        Detail, Dress, Part, Plate, Stand, Surface, Vertex, hash, mesh, plate, sawn, stem_radius,
        wound,
    },
    species::Tree,
};
use oxel_ground::{Clod, Location};
use oxel_systems::Slot;

/// How a stem ends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Edge {
    #[default]
    Grown,
    Sawn,
    Torn,
}

/// A tree that moved, or a part of one. Make its [`mesh`](Self::mesh) once, and
/// again when its [`form`](Self::form) is another. Then [`pose`](Self::pose) each
/// vertex in every frame, or let a shader do the same with the links as bones.
#[derive(Clone, Debug)]
pub struct Drawn {
    pub slot: Slot,
    pub name: Name,
    pub tree: Tree,
    /// Makes [`mesh`](fn@mesh) draw this tree and no other.
    pub looks: u32,
    /// The metres below count from here.
    pub origin: Location,
    /// From the lowest to the highest.
    pub links: Vec<Held>,
    /// Its lower and its upper end.
    pub ends: [Edge; 2],
    /// Radius and depth of the plate and the share of its soil that it has kept,
    /// once some of it has come out of the ground.
    pub plate: Option<[f64; 3]>,
    /// Where the foot of its plate grew, m from the origin, also once it has left.
    pub home: Option<DVec3>,
    /// The soil on it, to give it the colour of its place.
    pub clod: Option<Clod>,
    /// Its roots at the edge of the plate, once some of it has come out of the ground.
    pub roots: Vec<Root>,
    /// How the lower and the upper end broke. None where it grew or was sawn.
    pub breaks: [Option<Break>; 2],
    /// Whether roots still hold it, and the shares of them that slid out of the
    /// soil and that broke.
    pub rooted: bool,
    pub gave: [f64; 2],
    /// How far the stem has yielded where it did most, over what breaks it.
    pub strain: f64,
    /// Share of the sway of a standing tree, see [`Sway`](crate::sway::Sway), that comes
    /// on top.
    pub sways: f64,
    pub asleep: bool,
    /// Its turn about the vertical when it still stood.
    pub yaw: f64,
    /// How its lowest link is turned while the body is upright.
    pub stood: DQuat,
}
/// All roots that leave a plate at one place, as one with their section.
#[derive(Clone, Copy, Debug)]
pub struct Root {
    /// Where it leaves the plate and which way it goes, m from the foot, in the axes in which it
    /// grew. The lowest link carries it with its turn less `stood`.
    pub at: DVec3,
    pub out: DVec3,
    pub thick: f64,
    /// Whether it goes down under the stem as a taproot.
    pub taps: bool,
    /// How far it was drawn out at most, m, and the share of it that has parted, 0 to 1.
    pub stretch: f64,
    pub torn: f64,
    /// Share of it that slides out of the soil in one piece instead.
    pub slides: f64,
}
/// Where a stem broke.
#[derive(Clone, Copy, Debug)]
pub struct Break {
    /// Work that the bent stem had stored as it broke, J.
    pub energy: f64,
    /// How far the wood is split along the stem from there, m.
    pub long: f64,
    /// Seconds since both parts went their own ways.
    pub age: f64,
}
/// A break whose fibres still hold.
#[derive(Clone, Copy, Debug)]
pub struct Hinge {
    /// How far it is open, and at what angle it parts, rad.
    pub open: f64,
    pub parts: f64,
    /// The axis about which it opened, in the axes of the origin.
    pub way: DVec3,
    pub energy: f64,
}
/// One stiff piece of a stem.
#[derive(Clone, Copy, Debug)]
pub struct Held {
    /// Heights on the tree between which it lies.
    pub span: [f64; 2],
    /// Where its lower end is, and how it turned since it stood as in the mesh.
    pub at: DVec3,
    pub turn: DQuat,
    /// How much of the bow of the drawn stem is taken out at its lower end, m, and
    /// how much more with each metre. A stem that leans far is drawn as straight
    /// as the body is, or an oak would lie half a metre deep in the ground.
    pub bow: [DVec3; 2],
    /// How far its limbs still reach from the axis in eight directions, m, and how
    /// far they did.
    pub reach: [f64; WAYS],
    pub widest: f64,
    /// By how much the tips of the limbs on each of these sides are pushed aside by the
    /// ground, a body or a tree, m, in the axes of the origin.
    pub press: [DVec3; WAYS],
    /// The stem has broken at the lower end of this one, and still hangs on.
    pub hinge: Option<Hinge>,
}
impl Held {
    /// Where a point of the mesh comes to lie if this link carries it.
    pub fn put(&self, p: DVec3) -> DVec3 {
        let up = p.y - self.span[0];
        self.at + self.turn * (p.with_y(up) - self.bow[0] - up * self.bow[1])
    }
    /// The same as a matrix, for a shader.
    pub fn matrix(&self) -> DAffine3 {
        let bent = DMat3::from_cols(DVec3::X, DVec3::Y - self.bow[1], DVec3::Z);
        let turn = DMat3::from_quat(self.turn) * bent;
        DAffine3::from_mat3_translation(turn, self.put(DVec3::ZERO))
    }
}

/// Where the middle of the drawn stem is at even heights.
#[derive(Clone, Copy, Debug)]
pub struct Bow {
    high: f64,
    at: [DVec3; Bow::MARKS],
}
impl Bow {
    const MARKS: usize = 17;
    pub fn new(tree: &Tree, looks: u32) -> Self {
        let stand = Stand::new(tree, looks);
        let mark = |i| i as f64 / (Self::MARKS - 1) as f64 * tree.height;
        let at = std::array::from_fn(|i| DVec3::from_array(stand.stem(mark(i))).with_y(0.));
        Self {
            high: tree.height,
            at,
        }
    }
    fn at(&self, z: f64) -> DVec3 {
        let mark = (z / self.high).clamp(0., 1.) * (Self::MARKS - 1) as f64;
        let low = (mark as usize).min(Self::MARKS - 2);
        self.at[low].lerp(self.at[low + 1], mark - low as f64)
    }
}

impl Piece {
    pub fn drawn(&self, slot: Slot) -> Drawn {
        let yaw = DQuat::from_rotation_y(self.yaw);
        let mut stood = yaw;
        let (mut ends, mut turns) = (self.body.joints(), self.body.turns());
        if let Some((next, long)) = &self.next {
            let share = self.owes / long;
            for (end, to) in ends.iter_mut().zip(next.joints()) {
                *end = end.lerp(to, share);
            }
            for (turn, to) in turns.iter_mut().zip(next.turns()) {
                *turn = turn.slerp(to, share);
            }
        }
        let bones = self.body.links.iter().zip(ends.iter().zip(turns));
        let links = bones.map(|(l, (at, turn))| {
            let span = [l.from, l.from + l.long];
            // Straight from 70 degrees on, as it grew up to 20.
            let lean = (turn * DVec3::Y).y.clamp(-1., 1.).acos().to_degrees();
            let lies = ((lean - 20.) / 50.).clamp(0., 1.);
            let lies = lies * lies * (3. - 2. * lies);
            let [low, high] = span.map(|z| lies * self.bow.at(z));
            // Upright bodies are drawn as they leaned when they grew.
            let leans = leaning(self.leans.map(|v| (1. - lies) * v));
            if l.from == self.body.links[0].from {
                stood = leans * yaw;
            }
            let up = l.from * DVec3::Y;
            Held {
                span,
                at: *at + turn * (leans * up - up),
                turn: turn * leans * yaw,
                bow: [low, (high - low) / l.long],
                reach: l.limbs.reach,
                widest: l.limbs.widest,
                press: l.press,
                hinge: l.tear.map(|t| Hinge {
                    open: t.open,
                    parts: t.parts,
                    way: t.way,
                    energy: t.energy,
                }),
            }
        });
        let out = !self.body.is_rooted() || self.body.plate_lift() > 0.03;
        let plate = self.body.plate.as_ref().filter(|p| out && p.depth > 0.);
        let plate = plate.map(|p| {
            let kept = self
                .clod
                .map_or(1., |c| c.soil.iter().sum::<f64>() / self.dug.max(1e-9));
            [p.radius, p.depth, kept.min(1.)]
        });
        let root = |s: &crate::roots::Strand| Root {
            at: s.at,
            out: s.out,
            thick: s.thick,
            taps: s.path == Path::Tap,
            stretch: s.worst[0],
            torn: if self.body.is_rooted() { s.torn() } else { 1. },
            slides: s.slides,
        };
        let strands = self.body.strands().iter().filter(|_| plate.is_some());
        Drawn {
            slot,
            name: self.name,
            tree: self.body.tree,
            looks: super::looks(self.seed),
            origin: self.origin,
            links: links.collect(),
            ends: self.ends,
            plate,
            home: self.body.plate.as_ref().map(|p| p.home),
            clod: self.clod,
            roots: strands.map(root).collect(),
            breaks: self.breaks,
            rooted: self.body.is_rooted(),
            gave: self.gave,
            strain: self.body.strain()[1],
            sways: self.felt(self.owes)[1],
            asleep: self.asleep,
            yaw: self.yaw,
            stood,
        }
    }
}

impl Drawn {
    pub fn span(&self) -> [f64; 2] {
        let [first, last] = [0, self.links.len() - 1].map(|i| self.links[i].span);
        [first[0], last[1]]
    }
    /// Another number whenever the mesh is another: something broke, or soil fell
    /// off.
    pub fn form(&self) -> u64 {
        let mut sum = u64::from(self.looks);
        let mut add = |v: f64, step: f64| {
            sum = hash(sum as u32 ^ (sum >> 32) as u32, (v / step) as i32 as u32)
        };
        self.span().into_iter().for_each(|z| add(z, 0.01));
        self.ends.into_iter().for_each(|e| add(e as u8 as f64, 1.));
        let limbs = self.links.iter().flat_map(|l| l.reach);
        limbs.for_each(|r| add(r, 0.2));
        add(self.plate.map_or(-1., |[.., kept]| kept), 0.125);
        sum
    }
    /// Its triangles in metres, standing at the origin as it grew. What broke off
    /// is not there.
    pub fn mesh(&self, detail: Detail, dress: Dress) -> Vec<Part> {
        let [low, high] = self.span();
        // An end that grew keeps what sticks out: the flare under the ground.
        let grew = self.ends.map(|e| e == Edge::Grown);
        let from = if grew[0] { f64::NEG_INFINITY } else { low };
        let to = if grew[1] { f64::INFINITY } else { high };
        let mut parts = mesh(&self.tree, self.looks, detail, dress);
        let stand = Stand::new(&self.tree, self.looks);
        let middle = |y: f64| DVec3::from_array(stand.stem(y));
        let radius = |y: f64| stem_radius(&stand, y);
        let yaw = DQuat::from_rotation_y(self.yaw);
        for part in &mut parts {
            let wood = part.material.surface == Surface::Bark;
            for v in part.vertices.iter_mut().filter(|v| wood && v.limb == 0) {
                // All of the stem beyond a cut shrinks to its edge.
                let y = f64::from(v.hangs);
                let edge = y.clamp(from, to);
                if edge != y {
                    let out = DVec3::from_array(v.position.map(f64::from)) - middle(y);
                    let p = middle(edge) + radius(edge) / radius(y) * out;
                    (v.position, v.hangs) = (p.as_vec3().to_array(), edge as f32);
                }
            }
            let vertices = &part.vertices;
            let left = |f: &&[u32]| {
                let v = [0, 1, 2].map(|k| &vertices[f[k] as usize]);
                if wood && v[0].limb == 0 {
                    return [from, to]
                        .into_iter()
                        .all(|e| v.iter().any(|v| v.hangs != e as f32));
                }
                let hangs = f64::from(v[0].hangs);
                let sum = v.iter().fold(DVec3::ZERO, |s, v| {
                    s + DVec3::from_array(v.position.map(f64::from))
                });
                (from..=to).contains(&hangs) && self.reaches(hangs, yaw * sum / 3.)
            };
            part.indices = part
                .indices
                .chunks(3)
                .filter(left)
                .flatten()
                .copied()
                .collect();
        }
        if let Some([wide, deep, kept]) = self.plate {
            let mut under = plate(&Plate::new(&self.tree, self.looks, wide, deep), detail);
            // Roots are all that is left once most of the soil is gone.
            if kept < 0.3 {
                under.retain(|p| p.material.surface != Surface::Soil);
            }
            parts.extend(under);
        }
        for (end, z, up) in [(self.ends[0], low, false), (self.ends[1], high, true)] {
            let mut face = match end {
                Edge::Grown => continue,
                Edge::Torn => wound(2. * radius(z), self.looks ^ u32::from(up)),
                Edge::Sawn => sawn(2. * radius(z)),
            };
            for v in &mut face.vertices {
                let turn = |[x, y, z]: [f32; 3]| if up { [x, y, z] } else { [x, -y, -z] };
                let p = middle(z).as_vec3() + glam::Vec3::from_array(turn(v.position));
                (v.position, v.normal, v.hangs) = (p.to_array(), turn(v.normal), z as f32);
            }
            parts.push(face);
        }
        parts.retain(|p| !p.indices.is_empty());
        parts
    }
    /// Whether the limbs at a height are still as long as to `p`, in the axes in
    /// which it grew.
    fn reaches(&self, hangs: f64, p: DVec3) -> bool {
        let link = &self.links[self.link(hangs)];
        let way = (p.z.atan2(p.x) / (2. * PI) * WAYS as f64).round() as i32;
        let reach = link.reach[way.rem_euclid(WAYS as i32) as usize];
        // Some limbs grew longer than the crown is wide.
        reach >= 0.99 * link.widest || p.x.hypot(p.z) < reach
    }
    fn link(&self, hangs: f64) -> usize {
        let above = self.links.partition_point(|l| l.span[1] <= hangs);
        above.min(self.links.len() - 1)
    }
    /// The two links that carry what hangs at a height, and their shares. So a
    /// bend is round, where the links have a kink.
    pub fn bones(&self, hangs: f64) -> [(usize, f64); 2] {
        let i = self.link(hangs);
        let [from, to] = self.links[i].span;
        let along = ((hangs - from) / (to - from)).clamp(0., 1.);
        let next = if along < 0.5 {
            i.checked_sub(1)
        } else {
            Some(i + 1)
        };
        let next = next.filter(|k| *k < self.links.len()).unwrap_or(i);
        let share = 1. - (along - 0.5).abs();
        [(i, share), (next, 1. - share)]
    }
    /// A vertex of its mesh where it is now, in metres from its origin.
    pub fn pose(&self, v: &Vertex) -> Vertex {
        let [p, n] = [v.position, v.normal].map(|a| DVec3::from_array(a.map(f64::from)));
        let (mut at, mut normal) = (DVec3::ZERO, DVec3::ZERO);
        for (i, share) in self.bones(f64::from(v.hangs)) {
            at += share * self.links[i].put(p);
            normal += share * (self.links[i].turn * n);
        }
        Vertex {
            position: at.as_vec3().to_array(),
            normal: normal.normalize_or_zero().as_vec3().to_array(),
            ..*v
        }
    }
}
