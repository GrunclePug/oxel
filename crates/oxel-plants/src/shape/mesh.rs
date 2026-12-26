//! A tree as triangles.
use super::array::*;
use super::{
    foliage::{self, Tuft, UP},
    stand::{Stand, dice, hash, unit},
    surface::{self, Material, Surface},
};
use crate::{math::PI, species::Tree};

/// How near a mesh is looked at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detail {
    /// To 30 m, at most 20,000 triangles.
    Near,
    /// To 150 m, at most 2,500.
    Middle,
    /// Beyond, at most 150.
    Far,
}
impl Detail {
    pub const fn budget(self) -> usize {
        match self {
            Self::Near => 20_000,
            Self::Middle => 2_500,
            Self::Far => 150,
        }
    }
}

/// What a tree wears.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dress {
    /// 0 bare to 1 full. A dead tree has none.
    pub leaves: f32,
    /// Depth of the snow that lies on it, m.
    pub snow: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    /// What the surface makes of it, see `Surface`.
    pub uv: [f32; 2],
    /// Height on the stem at which it hangs, m. Bend and lean of the stem at
    /// that height carry it. On a shrub, its own height: every cane bends.
    pub hangs: f32,
    /// The limb of order 1 that carries it, 0 for the stem. A limb that broke
    /// takes its vertices along.
    pub limb: u16,
    /// How far it moves in wind, 0 for wood to 1.
    pub flutter: f32,
}

/// Triangles of one surface. Leaves are single sheets: draw both sides.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub material: Material,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

/// A part in the making.
pub struct Skin(pub Part);
impl Skin {
    pub fn new(material: Material) -> Self {
        Self(Part {
            material,
            vertices: vec![],
            indices: vec![],
        })
    }
    pub fn triangles(&self) -> usize {
        self.0.indices.len() / 3
    }
    pub fn vertex(
        &mut self,
        p: V3,
        n: V3,
        uv: [f64; 2],
        hangs: f64,
        limb: u16,
        flutter: f64,
    ) -> u32 {
        self.0.vertices.push(Vertex {
            position: p.map(|v| v as f32),
            normal: n.map(|v| v as f32),
            uv: uv.map(|v| v as f32),
            hangs: hangs as f32,
            limb,
            flutter: flutter as f32,
        });
        self.0.vertices.len() as u32 - 1
    }
    pub fn face(&mut self, a: u32, b: u32, c: u32) {
        self.0.indices.extend([a, b, c])
    }
    /// A leaf of a cluster. It is lit mostly as a piece of the crown's
    /// surface, so that a crown looks round and not like confetti.
    pub fn leaf(&mut self, t: &Tuft, p: [V3; 3], index: usize) {
        let mut own = unit(cross(sub(p[1], p[0]), sub(p[2], p[0])));
        if dot(own, t.away) < 0. {
            own = scale(own, -1.)
        }
        let snow = self.0.material.surface == Surface::Snow;
        let to = if snow { UP } else { t.away };
        let shade = 0.6 * t.tone + 0.4 * dice(t.seed, 201 + index as u32);
        let first = p.map(|p| {
            let local = scale(sub(p, t.at), 0.35 / t.long);
            let n = unit(add(add(to, scale(own, 0.4)), local));
            let far = (norm(sub(p, t.at)) / t.long).min(1.);
            let open = t.open * (0.75 + 0.25 * far);
            let flutter = if snow { 0. } else { 0.35 + 0.65 * far };
            self.vertex(p, n, [shade, open], t.hangs, t.limb, flutter)
        });
        self.face(first[0], first[1], first[2])
    }
    /// A twig as one triangle that shows its breadth from the side.
    pub fn blade(&mut self, t: &Tuft, from: V3, to: V3, thick: f64, index: usize) {
        let way = unit(sub(to, from));
        let round = 6. * dice(t.seed, 300 + index as u32);
        let across = unit(cross(way, [round.cos(), 0.2, round.sin()]));
        let wide = scale(across, 0.5 * thick);
        let n = unit(add(t.away, scale(cross(across, way), 0.5)));
        let long = norm(sub(to, from));
        let a = self.vertex(add(from, wide), n, [0., 0.], t.hangs, t.limb, 0.2);
        let b = self.vertex(sub(from, wide), n, [thick, 0.], t.hangs, t.limb, 0.2);
        let c = self.vertex(to, n, [0., long], t.hangs, t.limb, 0.6);
        self.face(a, b, c)
    }
    /// A round piece of wood.
    pub fn tube(
        &mut self,
        ends: [V3; 2],
        r: [f64; 2],
        sides: usize,
        hangs: f64,
        limb: u16,
        flutter: f64,
    ) {
        let axis = unit(sub(ends[1], ends[0]));
        let side = unit(cross(axis, [0.13, 0.31, 0.94]));
        let long = norm(sub(ends[1], ends[0]));
        let ring = |k: usize| (ends[k], r[k], k as f64 * long, hangs, flutter * k as f64);
        self.rings(&[ring(0), ring(1)], [side, cross(axis, side)], sides, limb)
    }
    /// A limb seen from afar, three triangles to a point.
    fn spike(&mut self, ends: [V3; 2], r: f64, hangs: f64, limb: u16) {
        let axis = unit(sub(ends[1], ends[0]));
        let side = unit(cross(axis, [0.13, 0.31, 0.94]));
        let other = cross(axis, side);
        let tip = self.vertex(ends[1], axis, [0., 0.], hangs, limb, 0.);
        let foot = [0., 1., 2.].map(|k| {
            let a = 2. * PI * k / 3.;
            let n = add(scale(side, a.cos()), scale(other, a.sin()));
            self.vertex(add(ends[0], scale(n, r)), n, [0., 0.], hangs, limb, 0.)
        });
        for k in 0..3 {
            self.face(foot[k], foot[(k + 1) % 3], tip)
        }
    }
    /// Snow along a limb, no deeper than it can hold.
    fn ridge(&mut self, ends: [V3; 2], r: [f64; 2], depth: f64, hangs: f64, limb: u16) {
        let side = unit(cross(sub(ends[1], ends[0]), UP));
        let row = [0, 1].map(|k| {
            let high = r[k] + depth.min(3. * r[k]);
            [(-0.95, 0.25 * r[k]), (0., high), (0.95, 0.25 * r[k])].map(|(s, up): (f64, f64)| {
                let p = add(add(ends[k], scale(side, s * r[k])), scale(UP, up));
                let n = unit(add(UP, scale(side, s)));
                self.vertex(p, n, [0.5, 0.], hangs, limb, 0.)
            })
        });
        for k in 0..2 {
            self.face(row[0][k], row[1][k], row[0][k + 1]);
            self.face(row[1][k], row[1][k + 1], row[0][k + 1]);
        }
    }
    /// Rings of middle, radius, metres along, height it hangs at and flutter,
    /// joined to a tube.
    pub fn rings(
        &mut self,
        rings: &[(V3, f64, f64, f64, f64)],
        [u, v]: [V3; 2],
        sides: usize,
        limb: u16,
    ) {
        let start = self.0.vertices.len() as u32;
        let around = rings[0].1.max(rings[rings.len() / 2].1);
        for &(middle, r, along, hangs, flutter) in rings {
            // The last corner is the first again, where the bark meets itself.
            for k in 0..=sides {
                let a = 2. * PI * k as f64 / sides as f64;
                let n = add(scale(u, a.cos()), scale(v, a.sin()));
                let p = add(middle, scale(n, r));
                self.vertex(p, n, [a * around, along], hangs, limb, flutter);
            }
        }
        let row = sides as u32 + 1;
        for i in 0..rings.len() as u32 - 1 {
            for k in 0..sides as u32 {
                let a = start + i * row + k;
                self.face(a, a + 1, a + row);
                self.face(a + 1, a + row + 1, a + row);
            }
        }
    }
}

/// How a crown is drawn: clusters, triangles in each, and how much longer
/// clusters and broader leaves are than grown, which fills the crown when
/// there are few.
struct Crown {
    count: usize,
    each: usize,
    grow: f64,
    fat: f64,
}
fn crown(shape: &str, detail: Detail) -> Crown {
    let c = |count, each, grow, fat| Crown {
        count,
        each,
        grow,
        fat,
    };
    use Detail::*;
    match (shape, detail) {
        ("palm", Near) => c(40, 650, 1., 1.),
        ("palm", Middle) => c(40, 74, 1., 5.),
        ("palm", Far) => c(40, 5, 1., 1.65),
        ("spruce", Near) => c(1100, 14, 1.55, 1.05),
        ("spruce", Middle) => c(280, 7, 1.45, 1.8),
        ("spruce", Far) => c(125, 1, 1.125, 1.6),
        ("pine", Near) => c(1100, 15, 1.65, 1.3),
        ("pine", Middle) => c(330, 6, 1.65, 2.4),
        ("pine", Far) => c(125, 1, 1.7, 1.),
        ("birch", Near) => c(1100, 15, 1.4, 0.95),
        ("birch", Middle) => c(290, 7, 1.4, 1.4),
        ("birch", Far) => c(125, 1, 1.63, 1.),
        ("oak", Near) => c(1100, 15, 1.35, 1.),
        ("oak", Middle) => c(340, 6, 1.35, 1.5),
        ("oak", Far) => c(120, 1, 1.85, 1.),
        (_, Near) => c(1100, 14, 1.2, 1.),
        (_, Middle) => c(340, 6, 1.25, 1.5),
        (_, Far) => c(125, 1, 2.28, 1.),
    }
}

/// How far out the crown reaches at each height.
struct Outline {
    low: f64,
    high: f64,
    reach: [f64; 12],
}
impl Outline {
    fn new(points: &[V3]) -> Self {
        let low = points.iter().map(|p| p[1]).fold(f64::MAX, f64::min);
        let high = points.iter().map(|p| p[1]).fold(f64::MIN, f64::max);
        let mut o = Self {
            low,
            high,
            reach: [0.05; 12],
        };
        for p in points {
            let i = o.bin(p[1]);
            o.reach[i] = o.reach[i].max(p[0].hypot(p[2]))
        }
        o
    }
    fn bin(&self, y: f64) -> usize {
        ((y - self.low) / (self.high - self.low).max(1e-3) * 11.99).clamp(0., 11.) as usize
    }
    /// 0 at the stem to 1 at the skin.
    fn open(&self, p: V3) -> f64 {
        let out = p[0].hypot(p[2]) / self.reach[self.bin(p[1])];
        let up = (p[1] - self.low) / (self.high - self.low).max(1e-3);
        out.max(up * up).clamp(0., 1.)
    }
}

/// Years in which dead limbs and twigs halve in number. A guess.
const SHEDS: f64 = 12.;

/// A tree in metres, foot of the stem at the origin, Y up, upright and still.
/// The same arguments give the same mesh, and all details of one tree have
/// the same limbs.
pub fn mesh(tree: &Tree, seed: u32, detail: Detail, dress: Dress) -> Vec<Part> {
    let stand = Stand::new(tree, seed);
    let shape = tree.kind.shape;
    let dead = tree.dead > 0.;
    let full = if dead {
        0.
    } else {
        dress.leaves.clamp(0., 1.) as f64
    };
    let snow = dress.snow.max(0.) as f64;
    let [mut bark, mut twig, mut leaf] = surface::of(shape, tree.height, dead).map(Skin::new);
    let mut white = Skin::new(surface::SNOW);
    let shrub = stand.shrub();
    let palm = shape == "palm";

    stem(&mut bark, &stand, detail);

    // Limbs, the thickest first, as many as the budget has room for.
    let limbs = &stand.shape.limbs;
    let mut gone = vec![false; limbs.len()];
    if dead {
        let left = 0.5f64.powf(tree.dead / SHEDS);
        for (i, l) in limbs.iter().enumerate() {
            let thin = 1. - (stand.limb(i).1[0] / (0.12 * tree.dbh)).min(1.);
            let kept = 1. - (1. - 0.85 * left) * thin;
            gone[i] = l.order > 0 && (gone[l.parent as usize] || dice(seed, 1000 + i as u32) > kept)
        }
    }
    let bare = full < 0.5;
    let (room, laden) = match detail {
        Detail::Near => (if bare { 6000 } else { 4500 }, 1500),
        Detail::Middle => (if bare { 900 } else { 500 }, 150),
        Detail::Far => (if bare { 45 } else { 9 }, 0),
    };
    let mut order: Vec<usize> = (0..limbs.len())
        .filter(|&i| limbs[i].order > 0 && !gone[i] && !palm)
        .collect();
    order.sort_by(|&a, &b| stand.limb(b).1[0].total_cmp(&stand.limb(a).1[0]));
    let hangs = |limb: u16, y: f64| {
        if shrub {
            y.max(0.)
        } else if limb == 0 {
            y.clamp(0., tree.height)
        } else {
            stand.limb(limb as usize).0[0][1]
        }
    };
    let mut used = 0;
    for (k, &i) in order.iter().enumerate() {
        let (ends, r) = stand.limb(i);
        let limb = stand.carrier[i];
        let at = hangs(limb, ends[0][1]);
        let sides = match detail {
            Detail::Near if r[0] > 0.05 => 6,
            Detail::Near if r[0] > 0.02 => 4,
            _ => 3,
        };
        // Near the eye all of them show, or the leaves on the others would hang
        // in the air. The thinnest are spikes if there is no room for more.
        let after = 3 * (order.len() - k - 1);
        let spiked = match detail {
            Detail::Near => used + 2 * sides + after > room,
            Detail::Middle => false,
            Detail::Far => true,
        };
        let more = if spiked { 3 } else { 2 * sides };
        if used + more > room {
            break;
        }
        used += more;
        let skin = if r[0] < 0.03 { &mut twig } else { &mut bark };
        if spiked {
            skin.spike(ends, r[0], at, limb);
            continue;
        }
        skin.tube(ends, r, sides, at, limb, 0.);
        let level = 1. - unit(sub(ends[1], ends[0]))[1].abs();
        if snow > 0. && level > 0.2 && white.triangles() + 4 <= laden {
            white.ridge(ends, r, snow * level.min(0.6) / 0.6, at, limb)
        }
    }

    // Clusters.
    let plan = crown(shape, detail);
    let clusters = &stand.shape.clusters;
    let tall = stand.tall().sqrt();
    let tips: Vec<V3> = clusters
        .iter()
        .map(|c| {
            let long = c.size as f64 * stand.radius * tall;
            add(
                stand.place(c.limb as usize, c.at),
                scale(stand.way(c.out), long),
            )
        })
        .collect();
    let outline = Outline::new(&tips);
    let heart = [0., outline.low + 0.35 * (outline.high - outline.low), 0.];
    let squat = stand.radius / (outline.high - outline.low).max(0.1);
    let left = 0.6 * 0.5f64.powf(tree.dead / SHEDS);
    let room = detail.budget() - bark.triangles() - twig.triangles() - white.triangles();
    let count = plan.count.min(clusters.len()).min(room);
    // The first clusters hang farther out than all of them do.
    let bright = match (detail, shape) {
        (Detail::Far, "spruce") => 0.83,
        (Detail::Far, _) => 0.92,
        _ => 1.,
    };
    // Fewer clusters are longer, so that they cover as much.
    let thin = (clusters.len() as f64 / count as f64).sqrt();
    let pads = match detail {
        _ if snow <= 0.02 || palm => 0,
        Detail::Far => 0,
        _ if bare => 1,
        _ => 3,
    };
    // Of a palm: ribs.
    let spare = match detail {
        _ if !palm => 0,
        Detail::Near => 60 * count,
        Detail::Middle => 18 * count,
        Detail::Far => 0,
    };
    // Its twig shows to 30 m.
    let stalk = usize::from(detail == Detail::Near && !palm);
    let each = plan
        .each
        .min((room.saturating_sub(spare) / count.max(1)).saturating_sub(pads + stalk));
    for (i, (c, tip)) in clusters.iter().zip(&tips).take(count).enumerate() {
        let own = 5000 + i as u32;
        if dead && (gone[c.limb as usize] || dice(seed, own) > left) {
            continue;
        }
        let out = stand.way(c.out);
        let level = cross(out, UP);
        let side = if norm(level) > 0.05 {
            unit(level)
        } else {
            let a = 6. * dice(seed, own);
            unit(cross(out, [a.cos(), 0., a.sin()]))
        };
        let long = c.size as f64 * stand.radius * tall * plan.grow * thin;
        let limb = stand.carrier[c.limb as usize];
        let from = sub(*tip, heart);
        let away = if shape == "spruce" {
            // A cone, lit from the side and a little from above.
            unit(add(unit([tip[0], 0., tip[2]]), scale(UP, 0.45)))
        } else {
            unit([from[0], from[1] * 2. * squat + 0.15 * stand.radius, from[2]])
        };
        let at = sub(*tip, scale(out, long));
        let seat = (stalk > 0).then(|| {
            let [a, b] = stand.limb(c.limb as usize).0;
            let way = sub(b, a);
            let on = dot(sub(stand.place(c.limb as usize, c.at), a), way);
            let on = on / dot(way, way).max(1e-12);
            add(a, scale(way, on.clamp(0., 1.)))
        });
        // What grows right on the stem moves with the place where it does.
        let high = if limb == 0 { at[1] } else { tip[1] };
        let t = Tuft {
            at,
            out,
            side,
            up: cross(side, out),
            long,
            behind: if stalk > 0 {
                1. - 1. / (plan.grow * thin)
            } else {
                0.
            },
            seat,
            seed: hash(seed, own) as u32,
            hangs: hangs(limb, high),
            limb,
            open: if palm {
                1.
            } else {
                bright * outline.open(*tip)
            },
            away,
            // Broader when snow or many limbs took their share of the budget.
            fat: plan.fat * (plan.each as f64 / each.max(1) as f64).sqrt(),
            // Fronds yellow with age. The first are the youngest.
            tone: if palm {
                1. - (i as f64 / count as f64).powi(3)
            } else {
                dice(seed, own + 0x1_0000)
            },
        };
        // A half-bare tree has some of its leaves, also where a cluster is one.
        let green = (full * each as f64 + dice(seed, own + 0x2_0000)) as usize;
        if green > 0 {
            foliage::leaves(&mut leaf, shape, &t, green)
        }
        if palm && green > 0 && detail != Detail::Far {
            foliage::rib(&mut twig, &t, if detail == Detail::Near { 8 } else { 3 });
            if detail == Detail::Near && i < 8 && tree.height > 5. {
                foliage::nut(&mut twig, &t, i)
            }
        }
        let brown = each - green;
        // The first of the bare twigs is the same one.
        if stalk > 0 && brown == 0 {
            foliage::stalk(&mut twig, shape, &t)
        }
        if brown > 0 && !palm {
            let thick = match detail {
                Detail::Near => 0.012,
                Detail::Middle => 0.05,
                Detail::Far => 0.17,
            };
            foliage::twigs(&mut twig, shape, &t, brown, thick)
        }
        if pads > 0 && bare {
            foliage::line(&mut white, &t, snow)
        } else if pads > 0 && t.open > 0.35 {
            foliage::pad(&mut white, shape, &t, snow)
        }
    }
    [bark, twig, leaf, white]
        .into_iter()
        .map(|s| s.0)
        .filter(|p| !p.indices.is_empty())
        .collect()
}

/// Radius of the drawn stem, m: as the tree says at every height, wider at the
/// foot.
pub(crate) fn stem_radius(stand: &Stand, y: f64) -> f64 {
    let tree = &stand.tree;
    let share = if stand.shrub() {
        2. * stand.shape.limbs[0].radius[0] as f64
    } else {
        1.
    };
    let foot = 1. + 0.45 * (-y / (0.9 * tree.dbh)).exp();
    0.5 * share * foot * tree.diameter(y).max(0.004)
}
fn stem(skin: &mut Skin, stand: &Stand, detail: Detail) {
    let top = stand.top();
    let (sides, count) = match detail {
        Detail::Near => (12, 26),
        Detail::Middle => (5, 9),
        Detail::Far => (3, 2),
    };
    let rings: Vec<_> = (0..=count)
        .map(|i| {
            // Closer together at the foot, where it widens.
            let y = top * (i as f64 / count as f64).powf(1.5);
            (
                stand.stem(y.min(0.999 * top)),
                stem_radius(stand, y),
                y,
                y,
                0.,
            )
        })
        .collect();
    skin.rings(&rings, [[1., 0., 0.], [0., 0., -1.]], sides, 0)
}
