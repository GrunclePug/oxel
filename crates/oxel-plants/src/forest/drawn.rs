//! What a renderer needs of a tree that moved: a mesh that is cut where it broke,
//! and where each of its points goes.
use super::piece::Piece;
use crate::{
    grove::{Name, leaning},
    limbs::WAYS,
    math::*,
    roots::Path,
    shape::{
        Detail, Dress, Part, Plate, Stand, Surface, Timber, Vertex, hash, mesh, plate, structural,
        wound,
    },
    species::Tree,
};
use oxel_ground::{Clod, Location};
use oxel_systems::Slot;

/// How a stem ends.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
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
    /// The individual fronds of an awake palm, from its youngest onwards.
    pub fronds: Vec<crate::moving::Frond>,
    /// Its lower and its upper end.
    pub ends: [Edge; 2],
    /// What a saw has taken out of it so far.
    pub cuts: super::Cuts,
    /// What the saw left on the lower and upper ends. A log can have a notch
    /// at the butt even while somebody makes another cut farther along it.
    pub end_cuts: [super::Cuts; 2],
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
    /// How far it leaned as it grew, as a slope along X and Z. Its body is upright.
    pub leans: [f64; 2],
}
/// All roots that leave a plate at one place, as one with their section.
#[derive(Clone, Copy, Debug)]
pub struct Root {
    /// Where it leaves the plate and which way it goes, m from the foot, in the axes in which it
    /// grew. The body of the lowest link carries it.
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
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug)]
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
    /// This joint folds at the saw cut. Its exposed faces follow the
    /// kerfs already in the mesh.
    pub sawn: bool,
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
    /// Where its lower end is, and how it turned since it stood as in the mesh, see
    /// [`Drawn::lay`].
    pub at: DVec3,
    pub turn: DQuat,
    /// The same of the body, which grew upright, straight and with one stem.
    pub body: (DVec3, DQuat),
    /// 0 while it stands about as it grew, 1 once it leans far.
    pub lies: f64,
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
    /// Share of leaves and needle clusters left on this link, 0 to 1.
    pub leaves: f64,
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

/// Where the middles of the drawn stem and of its second leader are at even heights. They are
/// the same where it has but one.
#[derive(Clone, Copy, Debug)]
pub struct Bow {
    high: f64,
    at: [[DVec3; Bow::MARKS]; 2],
}
impl Bow {
    const MARKS: usize = 33;
    pub fn new(tree: &Tree, looks: u32) -> Self {
        let stand = Stand::new(tree, looks);
        let mark = |i| i as f64 / (Self::MARKS - 1) as f64 * tree.height;
        let line = |second: bool| {
            let at = |y| match second {
                true => stand.second(y),
                false => stand.stem(y),
            };
            std::array::from_fn(|i| DVec3::from_array(at(mark(i))).with_y(0.))
        };
        Self {
            high: tree.height,
            at: [false, true].map(line),
        }
    }
    /// How far it is aside of the foot at a height, m.
    pub fn at(&self, second: bool, z: f64) -> DVec3 {
        let line = &self.at[usize::from(second)];
        let mark = (z / self.high).clamp(0., 1.) * (Self::MARKS - 1) as f64;
        let low = (mark as usize).min(Self::MARKS - 2);
        line[low].lerp(line[low + 1], mark - low as f64)
    }
}

impl Piece {
    pub fn drawn(&self, slot: Slot) -> Drawn {
        let (mut ends, mut turns) = (self.body.joints(), self.body.turns());
        let mut fronds: Vec<_> = self.body.fronds().collect();
        if let Some((next, long)) = &self.next {
            let share = self.owes / long;
            for (tip, to) in fronds.iter_mut().zip(next.fronds()) {
                *tip = tip.towards(to, share);
            }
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
            Held {
                span,
                at: *at,
                turn,
                body: (*at, turn),
                lies: lies * lies * (3. - 2. * lies),
                bow: [DVec3::ZERO; 2],
                reach: l.limbs.reach,
                widest: l.limbs.widest,
                press: l.press,
                leaves: l.leaves,
                hinge: l.tear.map(|t| Hinge {
                    sawn: self
                        .body
                        .sawn
                        .is_some_and(|c| (c.height - l.from).abs() < 1e-5),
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
        let mut drawn = Drawn {
            slot,
            name: self.name,
            tree: self.body.tree,
            looks: super::looks(self.seed),
            origin: self.origin,
            links: links.collect(),
            fronds,
            ends: self.ends,
            cuts: self
                .sawing
                .as_ref()
                .map_or_else(Default::default, |w| w.cuts),
            end_cuts: self
                .end_cuts
                .each_ref()
                .map(|cut| cut.as_deref().copied().unwrap_or_default()),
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
            leans: self.leans,
        };
        drawn.lay(&self.bow, [1.; 2]);
        drawn
    }
}

fn lay(links: &mut [Held], yaw: f64, leans: [f64; 2], bow: &Bow, [across, up]: [f64; 2]) {
    let yaw = DQuat::from_rotation_y(yaw);
    let top = links.last().map_or(0., |l| l.span[1]);
    let mut below: Option<DVec3> = None;
    for l in links {
        let ((at, turn), [from, to]) = (l.body, l.span);
        let (long, stands) = (to - from, 1. - l.lies);
        let bows = l.span.map(|z| across * bow.at(false, z / up));
        l.bow = [l.lies * bows[0], l.lies / long * (bows[1] - bows[0])];
        let leans = leaning(leans.map(|v| stands * v));
        // By how much its middle is beside that of the body.
        let beside = |z: f64, bow: DVec3| {
            let up = z * DVec3::Y;
            turn * (leans * (up + yaw * (stands * bow)) - up)
        };
        let [low, high] = [beside(from, bows[0]), beside(to, bows[1])];
        // It begins where the one below ends, also in a fold between one that stands and one
        // that lies, and comes back to its body towards the top.
        let gap = below.map_or(DVec3::ZERO, |b| b - low);
        let back = (to - from) / (top - from).max(1e-9);
        let way = high - low + long * (turn * DVec3::Y);
        let [was, is] = [way, way - back * gap].map(|w| w.normalize_or(DVec3::Y));
        l.turn = (DQuat::from_rotation_arc(was, is) * turn * leans * yaw).normalize();
        l.at = at + low + gap - l.turn * (stands * bows[0]);
        let end = l.at + l.turn * (long * DVec3::Y + stands * bows[1]);
        below = Some(end - at - long * (turn * DVec3::Y));
    }
}

impl Drawn {
    /// Lays the stem of a mesh along the body. That stem leans and winds as the tree grew, and is
    /// straight once it lies, as the body is. `bow` belongs to the tree of the mesh, whose corners
    /// are drawn so many times as far across and as high.
    pub fn lay(&mut self, bow: &Bow, stretch: [f64; 2]) {
        lay(&mut self.links, self.yaw, self.leans, bow, stretch);
    }
    pub fn span(&self) -> [f64; 2] {
        let [first, last] = [0, self.links.len() - 1].map(|i| self.links[i].span);
        [first[0], last[1]]
    }
    /// Has the bar left a slot or a shaped end in the stem?
    pub fn sawing(&self) -> bool {
        !self.cuts.is_empty() || self.end_cuts.iter().any(|c| !c.is_empty())
    }
    /// Only the wood touched by the saw. The renderer can keep it while
    /// the branches bend, and update it when the nose moves a millimetre.
    pub fn saw_form(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut sum = std::hash::DefaultHasher::new();
        self.looks.hash(&mut sum);
        let mut mark = |v: f64| (v as f32).to_bits().hash(&mut sum);
        mark(self.tree.dbh);
        mark(self.tree.height);
        for cuts in [&self.cuts, &self.end_cuts[0], &self.end_cuts[1]] {
            mark(f64::from(u8::from(cuts.open)));
            for cut in cuts.notch.into_iter().chain([cuts.back]) {
                let Some(c) = cut else {
                    mark(-1.);
                    continue;
                };
                let [x, z] = c.way;
                for v in [c.height, x, z, c.climbs, c.bank, c.depth, c.strap, c.kerf] {
                    mark(v);
                }
                for v in c.other.unwrap_or([-1.; 2]) {
                    mark(v);
                }
                for v in c.tip.unwrap_or([0.; 2]) {
                    mark(v);
                }
            }
        }
        for b in self.breaks {
            mark(b.map_or(-1., |b| b.long));
        }
        sum.finish()
    }
    /// Another number whenever the mesh is another: something broke, or soil fell
    /// off.
    pub fn form(&self) -> u64 {
        let mut sum = u64::from(self.looks);
        for z in self.span() {
            sum = hash(sum as u32 ^ (sum >> 32) as u32, (z as f32).to_bits());
        }
        let mut add = |v: f64, step: f64| {
            sum = hash(sum as u32 ^ (sum >> 32) as u32, (v / step) as i32 as u32)
        };
        self.ends.into_iter().for_each(|e| add(e as u8 as f64, 1.));
        let limbs = self.links.iter().flat_map(|l| l.reach);
        limbs.for_each(|r| add(r, 0.2));
        add(self.plate.map_or(-1., |[.., kept]| kept), 0.125);
        if self.sawing() {
            sum ^= self.saw_form();
        }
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
        let wood = if self.sawing() {
            let bow = Bow::new(&self.tree, self.looks);
            Some(Timber::of(&parts).cut(self, &bow, [1.; 2], detail, Default::default()))
        } else {
            (grew != [true; 2])
                .then(|| Timber::of(&parts).between([low as f32, high as f32], self.ends))
        };
        let yaw = DQuat::from_rotation_y(self.yaw);
        for part in &mut parts {
            let left = |f: &&[u32; 3]| {
                let v = f.map(|i| part.vertices[i as usize]);
                if structural(part.material.surface, v[0].limb) {
                    return wood.is_none();
                }
                let hangs = f64::from(v[0].hangs);
                let sum = v.iter().fold(DVec3::ZERO, |s, v| {
                    s + DVec3::from_array(v.position.map(f64::from))
                });
                (from..=to).contains(&hangs) && self.reaches(hangs, yaw * sum / 3.)
            };
            part.indices = part
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .filter(left)
                .flatten()
                .copied()
                .collect();
            if wood.is_some() && !part.indices.is_empty() {
                // No unused copy of the uncut stem in a surviving branch.
                part.compact();
            }
        }
        if let Some(mut wood) = wood {
            wood.append(&mut parts);
            parts = wood;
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
            if end != Edge::Torn || !self.end_cuts[usize::from(up)].is_empty() {
                continue;
            }
            let stand = Stand::new(&self.tree, self.looks);
            for second in [false, true] {
                if second && !stand.is_forked_at(z) {
                    continue;
                }
                let (middle, radius) = stand.leader_at(second, z);
                let mut face = wound(2. * radius, self.looks ^ u32::from(up));
                for v in &mut face.vertices {
                    let turn = |[x, y, z]: [f32; 3]| if up { [x, y, z] } else { [x, -y, -z] };
                    let p = DVec3::from_array(middle).as_vec3()
                        + glam::Vec3::from_array(turn(v.position));
                    (v.position, v.normal, v.hangs) = (p.to_array(), turn(v.normal), z as f32);
                }
                parts.push(face);
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::species::*;

    /// A crooked tree that leans by 14 degrees broke at a third of its height. Its stump stands
    /// and its top lies: the drawn halves were 1.5 m apart.
    #[test]
    fn a_leaning_tree_stays_whole_in_a_fold() {
        let tree = Tree::aged(&PINE, 60.);
        let looks = crate::forest::PLAIN + 1;
        let (bow, stand) = (Bow::new(&tree, looks), Stand::new(&tree, looks));
        let cut = tree.height / 3.;
        let middle = |z: f64| DVec3::from_array(stand.stem(z));
        let fallen = DQuat::from_rotation_z(1.5);
        for (over, lies) in [(DQuat::IDENTITY, 0.), (fallen, 0.5), (fallen, 1.)] {
            let link = |span: [f64; 2], at, turn, lies| Held {
                span,
                at,
                turn,
                body: (at, turn),
                lies,
                bow: [DVec3::ZERO; 2],
                reach: [0.; WAYS],
                widest: 0.,
                press: [DVec3::ZERO; WAYS],
                leaves: 1.,
                hinge: None,
            };
            let high = 0.5 * (cut + tree.height);
            let fold = cut * DVec3::Y;
            let mut links = [
                link([0., cut], DVec3::ZERO, DQuat::IDENTITY, 0.),
                link([cut, high], fold, over, lies),
                link(
                    [high, tree.height],
                    fold + (high - cut) * (over * DVec3::Y),
                    over,
                    lies,
                ),
            ];
            lay(&mut links, 0.7, [0.25, 0.], &bow, [1.; 2]);
            for w in links.windows(2) {
                let z = w[0].span[1];
                let [low, high] = [&w[0], &w[1]].map(|l| l.put(middle(z)));
                assert!(low.distance(high) < 0.05, "{lies} at {z}: {low} {high}");
            }
            // It stands as it grew, and once it lies its tip is on the axis of the body. It may be
            // drawn farther along that, by as much as the stump leans.
            let root = links[0].turn * DVec3::Y;
            assert!((root - leaning([0.25, 0.]) * DVec3::Y).length() < 1e-9);
            let tip = links[2].put(middle(tree.height));
            let axis = over * DVec3::Y;
            let off = tip - fold - (tree.height - cut) * axis;
            let aside = off.reject_from(axis).length();
            assert!(lies < 1. || aside < 0.1 && off.length() < 2., "{off}");
        }
    }
}
