//! A tree as triangles.
use super::array::*;
use super::{
    foliage::{self, Cut, Tuft, UP},
    grow::{Bough, Growth, grow},
    pictures::{BARK, Kind},
    stand::{Stand, dice, hash, smooth, stem_radius, unit},
    surface::{self, Material},
};
use crate::{
    math::{DVec3, PI},
    species::Tree,
};

/// How near a mesh is looked at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detail {
    /// To 30 m, at most 40,000 triangles.
    Near,
    /// To 150 m, at most 5,000.
    Middle,
    /// Beyond, at most 300.
    Far,
    /// Beyond 1 km, at most 64 triangles.
    Distant,
}
impl Detail {
    pub const fn budget(self) -> usize {
        match self {
            Self::Near => 40_000,
            Self::Middle => 5_000,
            Self::Far => 300,
            Self::Distant => 64,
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

/// A root of the foot, and the second leader of a tree that forks. They are as firm as the stem.
pub const ROOT: u16 = u16::MAX;
pub const SECOND: u16 = ROOT - 1;
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    /// What the surface makes of it, see `Surface`.
    pub uv: [f32; 2],
    /// Height on the stem at which it hangs, m. Bend and lean of the stem at
    /// that height carry it. On a shrub, its own height: every cane bends.
    pub hangs: f32,
    /// The limb of order 1 that carries it, 0 for the stem, [`SECOND`] or [`ROOT`]. A limb that
    /// broke takes its vertices along.
    pub limb: u16,
    /// In a palm, the leaf index in growing order, starting at the bud.
    pub rib: Option<u8>,
    /// How far it moves in wind, 0 for wood to 1.
    pub flutter: f32,
    /// Which of its colours a piece has, 0 to 1, and how far out in the crown it hangs, 0
    /// deep inside to 1.
    pub tone: f32,
    pub open: f32,
    /// This shoot keeps its length when it stands for fewer of its neighbours.
    pub rim: bool,
}

/// Triangles of one surface. Leaves are single sheets: draw both sides.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub material: Material,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

#[cfg(test)]
impl Part {
    /// Whether a card begins with this vertex: no triangle joins it to one before it.
    pub fn starts(&self, vertex: u32) -> bool {
        let with = |f: &&[u32]| f.contains(&vertex);
        let mut of = self.indices.chunks(3).filter(with);
        of.next().is_some_and(|f| f[0] == vertex) && of.all(|f| f.iter().all(|i| *i >= vertex))
    }
}

/// A part in the making, and the tone of what comes next.
pub struct Skin {
    pub part: Part,
    pub tone: f64,
    pub open: f64,
}
impl Skin {
    pub fn new(material: Material) -> Self {
        Self {
            part: Part {
                material,
                vertices: vec![],
                indices: vec![],
            },
            tone: 0.5,
            open: 1.,
        }
    }
    pub fn triangles(&self) -> usize {
        self.part.indices.len() / 3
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
        self.part.vertices.push(Vertex {
            position: p.map(|v| v as f32),
            normal: n.map(|v| v as f32),
            uv: uv.map(|v| v as f32),
            hangs: hangs as f32,
            limb,
            rib: None,
            flutter: flutter as f32,
            tone: self.tone as f32,
            open: self.open as f32,
            rim: false,
        });
        self.part.vertices.len() as u32 - 1
    }
    pub fn face(&mut self, a: u32, b: u32, c: u32) {
        self.part.indices.extend([a, b, c])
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
        let start = self.part.vertices.len() as u32;
        let around = rings[0].1.max(rings[rings.len() / 2].1);
        for &(middle, r, along, hangs, flutter) in rings {
            for k in 0..=sides {
                let a = 2. * PI * k as f64 / sides as f64;
                let n = add(scale(u, a.cos()), scale(v, a.sin()));
                let p = add(middle, scale(n, r));
                self.vertex(
                    p,
                    n,
                    [mirrored(k, sides) * around, along],
                    hangs,
                    limb,
                    flutter,
                );
            }
        }
        self.join(start, rings.len(), sides);
    }
    /// The faces between rings of `sides` + 1 corners.
    fn join(&mut self, start: u32, rings: usize, sides: usize) {
        let row = sides as u32 + 1;
        for i in 0..rings as u32 - 1 {
            for k in 0..sides as u32 {
                let a = start + i * row + k;
                self.face(a, a + 1, a + row);
                self.face(a + 1, a + row + 1, a + row);
            }
        }
    }
    /// A round piece of wood that winds through places with a radius each.
    pub fn winds(
        &mut self,
        path: &[(DVec3, f64)],
        sides: usize,
        hangs: &dyn Fn(f64) -> f64,
        limb: u16,
    ) {
        let start = self.part.vertices.len() as u32;
        let last = path.len() - 1;
        let way = |k: usize| {
            let ahead = path[(k + 1).min(last)].0 - path[k.saturating_sub(1)].0;
            ahead.normalize_or(DVec3::Y)
        };
        let around = path[0].1.max(path[last / 2].1);
        let mut side = way(0).any_orthonormal_vector();
        let mut along = 0.;
        for (k, &(at, r)) in path.iter().enumerate() {
            let on = way(k);
            // Turned no more than the wood itself.
            side = (side - side.dot(on) * on).normalize_or(on.any_orthonormal_vector());
            let other = side.cross(on);
            if k > 0 {
                along += at.distance(path[k - 1].0);
            }
            for i in 0..=sides {
                let (s, c) = (2. * PI * i as f64 / sides as f64).sin_cos();
                let n = c * side + s * other;
                let p = at + r * n;
                let uv = [mirrored(i, sides) * around, along];
                self.vertex(p.to_array(), n.to_array(), uv, hangs(p.y), limb, 0.);
            }
        }
        self.join(start, path.len(), sides);
        let (end, r) = path[last];
        if r > BLUNT {
            let p = end + 0.5 * r * way(last);
            let first = self.part.vertices.len() as u32 - sides as u32 - 1;
            let tip = self.vertex(
                p.to_array(),
                way(last).to_array(),
                [0., along + r],
                hangs(p.y),
                limb,
                0.,
            );
            for i in 0..sides as u32 {
                self.face(first + i, first + i + 1, tip);
            }
        }
    }
    /// A limb seen from afar, three triangles to a point.
    fn spike(&mut self, ends: [V3; 2], r: f64, hangs: f64, limb: u16) {
        let axis = unit(sub(ends[1], ends[0]));
        let side = unit(cross(axis, [0.13, 0.31, 0.94]));
        let other = cross(axis, side);
        let long = norm(sub(ends[1], ends[0]));
        let tip = self.vertex(ends[1], axis, [r, hangs + long], hangs, limb, 0.);
        let foot = [0., 1., 2.].map(|k| {
            let a = 2. * PI * k / 3.;
            let n = add(scale(side, a.cos()), scale(other, a.sin()));
            self.vertex(
                add(ends[0], scale(n, r)),
                n,
                [k * r, hangs],
                hangs,
                limb,
                0.,
            )
        });
        for k in 0..3 {
            self.face(foot[k], foot[(k + 1) % 3], tip)
        }
    }
    /// Snow along a limb, no deeper than it can hold.
    fn ridge(&mut self, ends: [V3; 2], r: [f64; 2], depth: f64, hangs: f64, limb: u16) {
        let side = unit(cross(sub(ends[1], ends[0]), UP));
        let row = [0, 1].map(|k| {
            let high = r[k] + depth.min(2.2 * r[k]);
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
}
/// Ends of wood thicker than this are closed, m.
const BLUNT: f64 = 0.004;
/// The way around a tube to one of its corners over its radius. It goes there and back, so
/// that the picture on it meets itself whatever the tube measures.
fn mirrored(corner: usize, sides: usize) -> f64 {
    2. * PI * corner.min(sides - corner) as f64 / sides as f64
}

/// How far out the crown reaches at each height.
struct Outline {
    low: f64,
    high: f64,
    reach: [f64; 12],
}
impl Outline {
    /// `points` are places beside the nearer stem, see [`Stand::aside`].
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

/// What a level of detail has room for.
struct Plan {
    /// Sides and rings of the stem.
    stem: [usize; 2],
    /// Triangles for limbs, on a tree in leaf and on a bare one.
    wood: [usize; 2],
    /// Twigs at most, and how they are cut.
    twigs: usize,
    cut: Cut,
    /// Cushions of snow and pieces of each, and ridges on limbs.
    pads: [usize; 2],
    ridges: usize,
}
fn plan(tree: &Tree, detail: Detail) -> Plan {
    let p = |stem, wood, twigs, cut, pads, ridges| Plan {
        stem,
        wood,
        twigs,
        cut,
        pads,
        ridges,
    };
    let cut = |rows, folded| Cut { rows, folded };
    match detail {
        Detail::Near => {
            // Even, or the picture on it has no corner where it turns back.
            let sides = (4. + 34. * tree.dbh.sqrt()).clamp(8., 32.) as usize / 2 * 2;
            let rings = (10. + 1.4 * tree.height).min(44.) as usize;
            p(
                [sides, rings],
                [17_000, 26_000],
                3600,
                cut(3, true),
                [340, 3],
                400,
            )
        }
        Detail::Middle => p([8, 11], [900, 2400], 900, cut(2, false), [190, 2], 0),
        Detail::Far => p([3, 4], [18, 60], 132, cut(1, false), [66, 1], 0),
        Detail::Distant => p([3, 2], [3, 6], 25, cut(1, false), [6, 1], 0),
    }
}

/// A tree in metres, foot of the stem at the origin, Y up, upright and still.
/// The same arguments give the same mesh, and all details of one tree have
/// the same limbs.
pub fn mesh(tree: &Tree, seed: u32, detail: Detail, dress: Dress) -> Vec<Part> {
    TreeModel::new(tree, seed, dress).mesh(detail)
}

/// Same as [`mesh`], also returning the selected and enlarged leafy [`Tuft`]s at the
/// `foliage::card` call in emitted order so renderers can instance shoots on the same limbs.
pub fn mesh_with_tufts(
    tree: &Tree,
    seed: u32,
    detail: Detail,
    dress: Dress,
) -> (Vec<Part>, Vec<Tuft>) {
    TreeModel::new(tree, seed, dress).with_tufts(detail)
}

/// The limbs and crown of one size and form. A nursery can request
/// several levels without growing the same tree for each one.
pub struct TreeModel {
    stand: Stand,
    growth: Growth,
    full: f64,
    snow: f64,
    tufts: Vec<Tuft>,
    outline: super::crown::Crown,
}

impl TreeModel {
    pub fn new(tree: &Tree, seed: u32, dress: Dress) -> Self {
        let stand = Stand::new(tree, seed);
        let shape = tree.kind.shape;
        let dead = tree.dead > 0.;
        let full = if dead {
            0.
        } else {
            f64::from(dress.leaves.clamp(0., 1.))
        };
        let snow = f64::from(dress.snow.max(0.));
        // Evergreens bend under it.
        let laden = if matches!(shape, "spruce" | "pine") && !dead {
            smooth(0., 0.12, snow)
        } else {
            0.
        };
        let growth = grow(&stand, laden);

        let tufts = tufts(&growth, &stand);
        let outline = super::crown::Crown::of(
            surface::cards(shape),
            if dead {
                Kind::Dead
            } else if full < 0.5 {
                Kind::Bare
            } else {
                Kind::Leafy
            },
            if tree.kind.palm > 0. { &[] } else { &tufts },
        );
        Self {
            stand,
            growth,
            full,
            snow,
            tufts,
            outline,
        }
    }

    pub fn mesh(&self, detail: Detail) -> Vec<Part> {
        build_mesh(self, detail, None)
    }

    pub fn with_tufts(&self, detail: Detail) -> (Vec<Part>, Vec<Tuft>) {
        let mut emitted = Vec::new();
        let parts = build_mesh(self, detail, Some(&mut emitted));
        (parts, emitted)
    }
}

fn hanging(stand: &Stand, growth: &Growth, limb: usize, y: f64) -> f64 {
    if stand.shrub() {
        y.max(0.)
    } else if limb == 0 {
        y.clamp(0., stand.tree.height)
    } else {
        growth.boughs[limb].knots[0].y.max(0.)
    }
}

fn build_mesh(model: &TreeModel, detail: Detail, mut emitted: Option<&mut Vec<Tuft>>) -> Vec<Part> {
    let (stand, growth, tufts) = (&model.stand, &model.growth, &model.tufts);
    let (full, snow) = (model.full, model.snow);
    let (tree, seed) = (&stand.tree, stand.seed);
    let (shape, dead, palm) = (tree.kind.shape, tree.dead > 0., tree.kind.palm > 0.);
    let [mut bark, mut twig, mut leaf] = surface::of(shape, tree.height, dead).map(Skin::new);
    let mut dry = Skin::new(surface::dry());
    let mut bare_twigs = Skin::new(surface::twigs(shape));
    let mut white = Skin::new(surface::SNOW);
    let mut plan = plan(tree, detail);
    let bare = full < 0.5;
    let wintry = snow > 0.02;
    if bare && (!palm || tufts.is_empty()) && tufts.len() < 90 {
        // On a snag the limbs and stem are the outline.
        let spare = detail.budget().saturating_sub(2 * tufts.len());
        match detail {
            Detail::Middle => {
                plan.wood[1] = 3700;
                plan.stem = [14, 17];
            }
            Detail::Far => {
                plan.wood[1] = spare.saturating_sub(94).max(60);
                plan.stem = [5, 5];
            }
            Detail::Distant => {
                plan.wood[1] = spare.saturating_sub(24).max(9);
                if palm {
                    plan.stem = [5, 4];
                }
            }
            _ => {}
        }
    }

    // A bend needs more rings, or it has corners.
    let [sides, rings] = plan.stem;
    let rings = rings.max(if stand.has_kink() && detail != Detail::Distant {
        12
    } else {
        0
    });
    stem(&mut bark, stand, [sides, rings]);
    match detail {
        Detail::Near | Detail::Middle => roots(&mut bark, stand),
        Detail::Far | Detail::Distant => root_ridges(&mut bark, stand, detail),
    }
    let hangs = |limb, y| hanging(stand, growth, limb, y);
    let room = plan.wood[usize::from(full < 0.5)];
    let mut shown = pick(&growth.boughs, detail, room);
    if bare && (detail == Detail::Far || detail == Detail::Distant) && tufts.len() < 90 {
        snag(&growth.boughs, &mut shown);
    }
    // The silhouette of a cone with three sides is narrower than
    // that of a round, gently tapering branch. Match the visible area
    // of bare wood, including the fine tips between the retained limbs.
    let spike_scale = if bare && matches!(detail, Detail::Far | Detail::Distant) {
        let area = growth
            .boughs
            .iter()
            .skip(1)
            .flat_map(|b| b.knots.windows(2).zip(b.radii.windows(2)))
            .map(|(k, r)| (r[0] + r[1]) * k[0].distance(k[1]))
            .sum::<f64>();
        let represented = shown
            .iter()
            .map(|&(i, _)| {
                let b = &growth.boughs[i];
                b.radii[0]
                    * b.knots[0].distance(*b.knots.last().expect("each branch ends in a tip"))
            })
            .sum::<f64>();
        let cap = match (stand.shrub(), detail) {
            (true, Detail::Distant) if tufts.len() < 90 => 5.,
            (_, Detail::Distant) => 3.1,
            _ => 2.35,
        };
        let gain = if stand.shrub() && tufts.len() < 90 {
            1.12
        } else {
            1.
        };
        (gain * area / represented.max(1e-5)).clamp(1., cap)
    } else {
        1.
    };
    let mut ridges = 0;
    for (i, sides) in shown {
        let b = &growth.boughs[i];
        let limb = if b.order == 0 {
            SECOND
        } else {
            b.carrier as u16
        };
        let skin = match b.radii[0] {
            _ if b.dead && !dead => &mut dry,
            r if r < surface::thin(shape) => &mut twig,
            _ => &mut bark,
        };
        let ends = [b.knots[0], b.knots[b.knots.len() - 1]].map(|p| p.to_array());
        if matches!(detail, Detail::Far | Detail::Distant) {
            skin.spike(
                ends,
                spike_scale * b.radii[0],
                hangs(b.carrier, ends[0][1]),
                limb,
            );
            continue;
        }
        let path = path(b, stand, detail);
        // All of a branch goes with the height at which its limb leaves the stem.
        skin.winds(&path, sides, &|y| hangs(b.carrier, y), limb);
        for w in path.windows(2) {
            let level = 1. - (w[1].0 - w[0].0).normalize_or(DVec3::Y).y.abs();
            if snow > 0. && level > 0.25 && w[0].1 > 0.006 && ridges < plan.ridges {
                ridges += 1;
                white.ridge(
                    [w[0].0.to_array(), w[1].0.to_array()],
                    [w[0].1, w[1].1],
                    snow * level.min(0.6) / 0.6,
                    hangs(b.carrier, w[0].0.y),
                    limb,
                );
            }
        }
    }

    let wood = [&bark, &twig, &dry, &white]
        .into_iter()
        .map(|s| s.triangles());
    let room = detail.budget().saturating_sub(wood.sum::<usize>());
    if palm {
        let rows = match detail {
            Detail::Near | Detail::Middle => 12,
            Detail::Far | Detail::Distant => 2,
        };
        let cards = surface::cards(shape);
        let entire = tree.fronds().years < 1.;
        for (rib, t) in tufts.iter().enumerate() {
            if dead || t.out[1] < -0.85 {
                foliage::frond(
                    &mut bare_twigs,
                    cards,
                    Kind::Dead,
                    t,
                    rib as u8,
                    rows,
                    entire,
                );
            } else {
                foliage::frond(&mut leaf, cards, Kind::Leafy, t, rib as u8, rows, entire);
            }
        }
        if !dead && detail == Detail::Near && tree.height > 5. {
            (0..9).for_each(|i| foliage::nut(&mut twig, stand.stem(stand.top()), i, seed));
        }
    } else {
        let few = plan.twigs;
        let each = if bare {
            1
        } else {
            foliage::cushion(plan.pads[1])
        };
        let pads = if !wintry {
            0
        } else {
            let budget = room / (each + plan.cut.triangles());
            if detail == Detail::Distant {
                budget.min(tufts.len())
            } else {
                plan.pads[0].min(budget).min(tufts.len())
            }
        };
        let crown = &model.outline;
        let available = room.saturating_sub(pads * each);
        let mut cut = plan.cut;
        if detail == Detail::Middle || (detail == Detail::Far && tufts.len() * 12 <= available) {
            cut = Cut {
                rows: 3,
                folded: true,
            };
        }
        if !wintry && detail == Detail::Far && cut.triangles() == 2 && shape != "hazel" {
            cut.folded = true;
        }
        let all_folded = detail == Detail::Far && tufts.len() * cut.triangles() <= available;
        let mut rim = crown.rim(detail);
        if wintry && detail == Detail::Far {
            rim = &rim[..14.min(rim.len())];
        }
        let rim = &rim[..rim.len().min(available / cut.triangles())];
        let mut kept = vec![false; tufts.len()];
        for &i in rim {
            kept[i] = true;
        }
        let inside = available - rim.len() * cut.triangles();
        let count = tufts
            .len()
            .min(few)
            .min(rim.len() + inside / plan.cut.triangles());
        let drawn = spread(tufts.len())
            .filter(|&i| !kept[i])
            .take(count.saturating_sub(rim.len()))
            .collect::<Vec<_>>();
        // The large sprays hide more. Scale the selected sprays by the
        // share of leaf area they represent, not just their number.
        let area = |i: usize| tufts[i].long.powi(2);
        let whole = (0..tufts.len())
            .filter(|&i| !kept[i])
            .map(area)
            .sum::<f64>();
        let shown = drawn.iter().copied().map(area).sum::<f64>();
        let fewer = whole / shown.max(1e-9);
        let mut lies = 0;
        for i in rim.iter().copied().chain(drawn) {
            let mut t = tufts[i];
            t.rim = kept[i];
            // The outermost sprays also stand for the shaded ones inside.
            if matches!(detail, Detail::Far | Detail::Distant) {
                t.open *= 0.95;
            }
            if !t.rim {
                enlarge(&mut t, fewer, stand, detail);
                if detail == Detail::Distant && shape == "spruce" && fewer > 2. {
                    // A single flat plane replaces a folded, drooping
                    // spray. Vary its roll or it vanishes seen edge on.
                    let angle = if t.seed & 1 == 0 { 0.42 } else { -0.42 };
                    t.face = (crate::math::DQuat::from_axis_angle(
                        DVec3::from(t.out).normalize(),
                        angle,
                    ) * DVec3::from(t.face))
                    .to_array();
                }
                if detail != Detail::Near {
                    crown.fit(&mut t, detail);
                }
            }
            let own = i as u32;
            // A half-bare tree has leaves on some of its twigs.
            let (skin, kind) = match () {
                () if dead => (&mut bare_twigs, Kind::Dead),
                () if dice(seed, own + 0x2_0000) < full => (&mut leaf, Kind::Leafy),
                () => (&mut bare_twigs, Kind::Bare),
            };
            let cards = surface::cards(shape);
            foliage::card(
                skin,
                cards,
                kind,
                &t,
                if t.rim || all_folded { cut } else { plan.cut },
            );
            if kind == Kind::Leafy
                && let Some(out) = emitted.as_deref_mut()
            {
                out.push(t);
            }
            // Where the sky is over it.
            if lies < pads && t.open > 0.3 {
                lies += 1;
                if kind == Kind::Leafy {
                    foliage::pad(&mut white, cards, &t, snow, plan.pads[1]);
                } else {
                    foliage::line(&mut white, &t, snow, detail == Detail::Distant);
                }
            }
        }
    }
    [bark, twig, dry, leaf, bare_twigs, white]
        .into_iter()
        .map(|s| s.part)
        .filter(|p| !p.indices.is_empty())
        .collect()
}

/// After it loses its leaves, even a thin limb can be the highest
/// point of a tree. Favour the paths to such tips along with the thickest wood.
fn snag(boughs: &[Bough], shown: &mut [(usize, usize)]) {
    if shown.len() + 1 >= boughs.len() || shown.is_empty() {
        return;
    }
    let mut votes = vec![0u32; boughs.len()];
    for &axis in super::crown::SIDES.iter() {
        let mut reach = f64::NEG_INFINITY;
        let mut tip = 0;
        for (i, b) in boughs.iter().enumerate() {
            let d = b.knots.last().expect("each branch ends in a tip").dot(axis);
            if d > reach {
                tip = i;
                reach = d;
            }
        }
        while tip > 0 {
            votes[tip] += 1;
            tip = boughs[tip].parent;
        }
    }
    // The longest cracks between canes are closed by their thicker
    // branches. On the sides prefer any outstanding tips.
    let mut order: Vec<usize> = (1..boughs.len()).collect();
    let score = |i: usize| boughs[i].radii[0] * (1. + f64::from(votes[i]).sqrt());
    order.sort_by(|&a, &b| score(b).total_cmp(&score(a)).then(a.cmp(&b)));
    order.truncate(shown.len());
    order.sort_by(|&a, &b| {
        boughs[b].radii[0]
            .total_cmp(&boughs[a].radii[0])
            .then(a.cmp(&b))
    });
    for (piece, index) in shown.iter_mut().zip(order) {
        piece.0 = index;
    }
}

/// Which boughs a level shows, the thickest first, and with how many sides.
fn pick(boughs: &[Bough], detail: Detail, room: usize) -> Vec<(usize, usize)> {
    let mut order: Vec<usize> = (1..boughs.len()).collect();
    // One that carries another is never behind it.
    order.sort_by(|&a, &b| {
        boughs[b].radii[0]
            .total_cmp(&boughs[a].radii[0])
            .then(a.cmp(&b))
    });
    let sides = |i: usize, less: usize| {
        let sides = match (detail, boughs[i].radii[0]) {
            (Detail::Near, r) if r > 0.09 => 12,
            (Detail::Near, r) if r > 0.045 => 8,
            (Detail::Near, r) if r > 0.02 => 6,
            (Detail::Near, r) if r > 0.009 => 4,
            (Detail::Middle, r) if r > 0.05 => 4,
            _ => 3,
        };
        (sides - less.min(sides - 3)).max(3)
    };
    let cost = |i: usize, sides: usize| match detail {
        Detail::Far | Detail::Distant => 3,
        Detail::Near => 2 * sides * (boughs[i].knots.len() + 1) + sides,
        Detail::Middle => 2 * sides * boughs[i].knots.len().div_ceil(2) + sides,
    };
    // Near the eye all of them show, or the leaves on the others would hang in the air.
    let less = (0..9)
        .find(|less| {
            order
                .iter()
                .map(|&i| cost(i, sides(i, *less)))
                .sum::<usize>()
                <= room
        })
        .unwrap_or(0);
    let mut used = 0;
    order
        .into_iter()
        .map(|i| (i, sides(i, less)))
        .take_while(|&(i, sides)| {
            used += cost(i, sides);
            used <= room
        })
        .collect()
}

/// Places and radii along a bough as it is drawn. One on the stem grows out of a collar, which
/// begins under the bark and ends outside of it.
pub(super) fn path(b: &Bough, stand: &Stand, detail: Detail) -> Vec<(DVec3, f64)> {
    let all = || b.knots.iter().copied().zip(b.radii.iter().copied());
    if detail != Detail::Near {
        let last = b.knots.len() - 1;
        return all()
            .enumerate()
            .filter(|(k, _)| k % 2 == 0 || *k == last)
            .map(|(_, p)| p)
            .collect();
    }
    if b.order != 1 || stand.shrub() {
        return all().collect();
    }
    let mut far = 0.;
    let along: Vec<f64> = b
        .knots
        .iter()
        .scan(b.knots[0], |last, &knot| {
            far += knot.distance(std::mem::replace(last, knot));
            Some(far)
        })
        .collect();
    let at = |d: f64| {
        let k = along.partition_point(|&a| a <= d).clamp(1, along.len() - 1);
        let part = (d - along[k - 1]) / (along[k] - along[k - 1]).max(1e-6);
        b.knots[k - 1].lerp(b.knots[k], part)
    };
    // One that rises steeply is in the stem for longer.
    let way = (b.knots[1] - b.knots[0]).normalize_or(DVec3::X);
    let level = way.with_y(0.).length().max(0.35);
    let high = b.knots[0].y;
    let on_second = b.parent > 0;
    let wide = if on_second {
        stand.second_radius(high)
    } else {
        stem_radius(stand, high)
    };
    let r = b.radii[0];
    let (skin, out) = (wide / level, 1.8 * r / level);
    if far < 1.5 * (skin + out) {
        return all().collect();
    }
    let collar = |d: f64, swells: f64| (at(d), (swells * r).min(0.8 * wide).max(r));
    let mut path = vec![
        collar(skin - 0.5 * r, 1.75),
        collar(skin + 0.35 * out, 1.35),
        collar(skin + out, 1.),
    ];
    path.extend(
        all()
            .zip(&along)
            .filter(|(_, d)| **d > skin + 1.2 * out)
            .map(|k| k.0),
    );
    path
}

/// The twigs of a tree with their light.
fn tufts(growth: &Growth, stand: &Stand) -> Vec<Tuft> {
    let palm = stand.tree.kind.palm > 0.;
    let tip = |s: &super::grow::Sprig| (s.foot + s.long * s.out).to_array();
    let tips: Vec<V3> = growth.sprigs.iter().map(tip).collect();
    if tips.is_empty() {
        return vec![];
    }
    let beside = |p: &V3| {
        let [x, z] = stand.aside(*p);
        [x, p[1], z]
    };
    let outline = Outline::new(&tips.iter().map(beside).collect::<Vec<_>>());
    let high = outline.high - outline.low;
    let squat = stand.radius / high.max(0.1);
    // Bent stems carry their crowns aside.
    let heart = stand.stem(outline.low + 0.35 * high);
    let count = growth.sprigs.len() as f64;
    let each = growth.sprigs.iter().zip(&tips).enumerate();
    each.map(|(i, (s, tip))| {
        let carrier = growth.boughs[s.bough].carrier;
        let own = 5000 + i as u32;
        let from = sub(*tip, heart);
        let away = if stand.tree.kind.shape == "spruce" {
            // A cone, lit from the side and a little from above.
            unit(add(unit([from[0], 0., from[2]]), scale(UP, 0.45)))
        } else {
            unit([from[0], from[1] * 2. * squat + 0.15 * stand.radius, from[2]])
        };
        Tuft {
            rim: false,
            at: s.foot.to_array(),
            out: s.out.to_array(),
            face: s.face.to_array(),
            long: s.long,
            sags: s.sags,
            seed: hash(stand.seed, own) as u32,
            hangs: hanging(stand, growth, carrier, s.foot.y),
            limb: carrier as u16,
            open: if palm { 1. } else { outline.open(beside(tip)) },
            away,
            // Fronds yellow with age. The first are the youngest.
            tone: if palm {
                1. - (i as f64 / count).powi(3)
            } else {
                dice(stand.seed, own + 0x1_0000)
            },
        }
    })
    .collect()
}
/// Numbers below `count` in an order in which any first few lie evenly among all of them.
fn spread(count: usize) -> impl Iterator<Item = usize> {
    let bits = count.next_power_of_two().trailing_zeros();
    (0..1usize << bits)
        .map(move |i| {
            if bits == 0 {
                0
            } else {
                i.reverse_bits() >> (usize::BITS - bits)
            }
        })
        .filter(move |i| *i < count)
}
/// Makes one twig stand for several, so that a crown hides as much with fewer of them. Its
/// tip stays where it was, or the crown would grow.
fn enlarge(t: &mut Tuft, fewer: f64, stand: &Stand, detail: Detail) {
    if fewer <= 1.01 {
        return;
    }
    let share = match (stand.shrub(), detail) {
        (true, Detail::Distant) => 1.39,
        (true, _) => 0.95,
        _ => 1.15,
    };
    let most = share * stand.radius.max(0.3) + 0.2;
    // Canes hide a good part of what a shrub does, and far ones have few.
    let more = match (detail, stand.tree.kind.shape) {
        (Detail::Far, "hazel") => 1.21 + 0.19 * smooth(4., 16., fewer),
        (Detail::Far, "birch") => 1.08 + 0.04 * stand.tree.open,
        (Detail::Distant, "hazel") => 1.15,
        // Tufts of needles overlap less when they are fewer.
        (Detail::Far | Detail::Distant, "pine") => 1.02,
        // Low limbs hang behind one another.
        (Detail::Distant, "birch") => 1.08 + 0.06 * stand.tree.open,
        // Its cone is shut where light reaches all of it.
        (Detail::Far | Detail::Distant, "spruce") => 1.09 - 0.07 * stand.tree.open,
        (Detail::Far | Detail::Distant, _) => 1.07,
        _ => 1.,
    };
    let lanky = (stand.tree.height / stand.radius.max(0.1) - 4.).clamp(0., 8.) / 8.;
    let extra = match (detail, stand.tree.kind.shape) {
        (Detail::Distant, "spruce") => 1.04 + 0.36 * lanky,
        (Detail::Distant, "birch") => 1.2 + 0.38 * lanky,
        (Detail::Distant, "pine") => 1.18 + 0.32 * lanky,
        (Detail::Distant, "oak") => 0.98,
        (Detail::Distant, _) => 1.03,
        (Detail::Far, "spruce") => 1.005 + 0.028 * stand.tree.open,
        (Detail::Far, "hazel") => 1.035 + 0.075 * smooth(4., 12., fewer),
        (Detail::Far, "birch") => {
            1. + 0.06 * smooth(3., 5., fewer)
                + 0.10 * smooth(5., 17., fewer)
                + 0.08 * smooth(22., 48., fewer)
        }
        (Detail::Far, _) => 1.02,
        _ => 1.,
    };
    let long = extra * (more * t.long * fewer.sqrt()).min(most.max(t.long));
    let back = match detail {
        Detail::Near => 0.,
        Detail::Middle => 0.6,
        Detail::Far | Detail::Distant => 0.95,
    };
    t.at = sub(t.at, scale(t.out, back * (long - t.long)));
    t.long = long;
    if matches!(detail, Detail::Far | Detail::Distant) && stand.tree.dead == 0. {
        // Such a card is a good part of the crown wide, so its middle stays inside.
        let inside = if stand.shrub() { 0.82 } else { 0.9 } * stand.radius;
        for along in [long, 0.] {
            let [x, z] = stand.aside(add(t.at, scale(t.out, along)));
            let from = x.hypot(z);
            let over = (from - inside).max(0.) / from.max(1e-3);
            t.at = sub(t.at, [over * x, 0., over * z]);
        }
    }
}

/// How long the torn end of a dead stem is, over its thickness there.
const SPLIT: f64 = 2.8;
/// The stem with the ridges of its roots, its unevenness and, if its top is gone, splinters.
fn stem(skin: &mut Skin, stand: &Stand, [sides, count]: [usize; 2]) {
    let (tree, top) = (&stand.tree, stand.top());
    let first = skin.part.vertices.len() as u32;
    let broken = tree.is_broken();
    // Wood that broke off is torn over this length.
    let split = match broken {
        true => (SPLIT * tree.diameter(top)).min(0.4 * top),
        false => 0.,
    };
    // Closer together at the foot, where it widens.
    let high = |i: usize| {
        if broken && i == count {
            return top;
        }
        let s = i as f64 / (count - usize::from(broken)) as f64;
        (top - split) * (0.35 * s * s * s + 0.65 * s.powf(1.6))
    };
    let around = tiles(skin.part.material, stand);
    let mut along = 0.;
    let mut rows: Vec<Vec<(V3, [f64; 2])>> = vec![];
    for i in 0..=count {
        let y = high(i);
        let (middle, r) = (stand.stem(y), stem_radius(stand, y));
        // On a bare palm nearly all the projected area belongs to
        // the trunk. Match its mean width by preserving circumference.
        let r = if tree.kind.palm > 0. && tree.dead > 0. && sides <= 5 {
            let half = PI / sides as f64;
            r * half / half.sin()
        } else {
            r
        };
        let (turns, whole) = around(y);
        if i > 0 {
            // The picture shrinks along the stem as it does around it.
            let shrinks = (turns / (2. * PI * r)).clamp(0.5, 4.);
            along += (y - high(i - 1)) * shrinks;
        }
        let row = (0..=sides).map(|k| {
            let a = 2. * PI * (k % sides) as f64 / sides as f64;
            let r = r * if i == count && !broken {
                // At the stump of an old palm the whole terminal whorl
                // is visible. Only its last few centimetres taper.
                if tree.kind.palm > 0. && tree.dead > 0. && count < 10 {
                    1.
                } else {
                    0.6
                }
            } else {
                stand.outline(y, -a)
            };
            // It was torn off to one side, where it stood in the end by its last splinters.
            let down = if broken && i == count {
                let jag = dice(stand.seed, 700 + (k % sides) as u32);
                split * (0.55 * (0.5 - 0.5 * a.cos()) + 0.4 * jag)
            } else {
                0.
            };
            let u = if whole {
                turns * k as f64 / sides as f64
            } else {
                turns / (2. * PI) * mirrored(k, sides)
            };
            let r = if tree.dead > 0. && sides <= 6 {
                r * match sides {
                    3 => 1.22,
                    _ => 1.07,
                }
            } else {
                r
            };
            let p = add(middle, [r * a.cos(), -down, -r * a.sin()]);
            (p, [u, along])
        });
        rows.push(row.collect());
    }
    for (i, row) in rows.iter().enumerate() {
        let (below, above) = (&rows[i.saturating_sub(1)], &rows[(i + 1).min(count)]);
        for (k, (p, uv)) in row.iter().enumerate() {
            let k = k % sides;
            let round = sub(row[(k + 1) % sides].0, row[(k + sides - 1) % sides].0);
            let n = unit(cross(round, sub(above[k].0, below[k].0)));
            // Outwards, whatever the order.
            let out = sub(*p, stand.stem(p[1]));
            let n = if dot(n, [out[0], 0., out[2]]) < 0. {
                scale(n, -1.)
            } else {
                n
            };
            skin.vertex(*p, n, *uv, p[1].max(0.), 0, 0.);
        }
    }
    skin.join(first, count + 1, sides);
    // A blunt end, or the hollow heart of a broken one.
    let end = skin.part.vertices.len() as u32 - sides as u32 - 1;
    let middle = stand.stem(top);
    let y = middle[1] - 0.7 * split;
    let tip = skin.vertex([middle[0], y, middle[2]], UP, [0., along], y, 0, 0.);
    for k in 0..sides as u32 {
        skin.face(end + k, end + k + 1, tip);
    }
}
/// How many metres of picture go around the stem at a height, and whether they are whole
/// pages, which meet without a seam. A thin stem has half a turn of it there and back.
fn tiles(material: Material, stand: &Stand) -> impl Fn(f64) -> (f64, bool) {
    let round = 2. * PI * stem_radius(stand, 1.3f64.min(0.3 * stand.top()));
    let pages = material.pages.unwrap_or([0; 2]);
    let wide = pages.map(|p| f64::from(BARK[usize::from(p)].metres));
    // Bark is finer on thin stems, down to a third.
    let whole = wide.iter().all(|w| round > 0.3 * w);
    let [foot, up] = wide.map(|w| {
        if whole {
            (round / w).round().max(1.) * w
        } else {
            round
        }
    });
    let [from, to] = material.turns.map(f64::from);
    move |y| {
        // Where one bark gives way to the other.
        let turned = (y - from) / (to - from).max(0.01);
        (foot + (up - foot) * smooth(0.35, 0.65, turned), whole)
    }
}
/// The way of one of those roots, as places and radii from 0 at the stem to 1, where nobody
/// sees it any more, and its radius at the stem.
pub(super) fn course(stand: &Stand, i: usize) -> (impl Fn(f64) -> (DVec3, f64), f64) {
    let root = stand.roots[i];
    let foot = stem_radius(stand, 0.);
    let dice = |k: u32| dice(stand.seed, 800 + 8 * i as u32 + k);
    let out = DVec3::new(root.way.cos(), 0., root.way.sin());
    let aside = DVec3::new(-out.z, 0., out.x);
    let thick = foot * (0.25 + 0.2 * root.swells);
    let winds = if root.again { 0.34 } else { 0.2 } * root.long * (dice(0) - 0.5);
    let phase = 5. * dice(1);
    let at = move |t: f64| {
        let r = thick * (1. - 0.55 * t);
        // Its back sinks from the ridge that it made in the stem into the ground.
        let mut back = 1.2 * thick * (1. - t / root.dives);
        if root.again {
            let up = (t - 0.75) / 0.13;
            back = back.max(-0.4 * thick) + 0.75 * thick * (-up * up).exp();
            back -= 1.6 * thick * smooth(0.86, 1., t);
        }
        let high = back - r;
        let bow = winds * ((3.6 * t + phase).sin() - phase.sin());
        (
            (0.6 * foot + root.long * t) * out + bow * aside + high * DVec3::Y,
            r,
        )
    };
    (at, thick)
}
/// Preserve the visible backs of surface roots in the middle distance.
/// By the last view of a root even the thickest usually spans one pixel.
/// Keep the ridge between its two shoulders until it dives into the ground.
fn root_ridges(skin: &mut Skin, stand: &Stand, detail: Detail) {
    for (i, root) in stand.roots.iter().enumerate() {
        let (at, thick) = course(stand, i);
        let aside = thick * DVec3::new(-root.way.sin(), 0., root.way.cos());
        if detail == Detail::Distant {
            let (end, _) = at(if root.again { 0.84 } else { root.dives });
            if end.with_y(0.).length() > 0.45 {
                let base = at(0.).0.with_y(0.35 * thick);
                let a = skin.vertex((base - aside).to_array(), UP, [0., 0.], 0., ROOT, 0.);
                let b = skin.vertex(
                    (base + aside).to_array(),
                    UP,
                    [0., 2. * thick],
                    0.,
                    ROOT,
                    0.,
                );
                let c = skin.vertex(
                    end.with_y(0.).to_array(),
                    UP,
                    [base.distance(end), thick],
                    0.,
                    ROOT,
                    0.,
                );
                skin.face(a, b, c);
            }
            continue;
        }
        let mut ridge = |a: f64, b: f64| {
            let (first, _) = at(a);
            let (last, _) = at(b);
            if first.distance(last) < 0.09 {
                return;
            }
            let vert = |skin: &mut Skin, p: DVec3, t, u| {
                skin.vertex(p.to_array(), UP, [t, u], 0., ROOT, 0.)
            };
            let l = vert(skin, first.with_y(0.) - aside, 0., 0.);
            let r = vert(skin, first.with_y(0.) + aside, 0., 2. * thick);
            let top = vert(skin, first.with_y(thick), 0., thick);
            let end = vert(skin, last.with_y(0.), first.distance(last), thick);
            skin.face(l, top, end);
            skin.face(top, r, end);
        };
        ridge(0., root.dives);
        if root.again {
            ridge(0.66, 0.84);
        }
    }
}
/// Roots that run out from the ridges of the foot and dive into the ground while they are
/// still thick, so nobody sees one end.
fn roots(skin: &mut Skin, stand: &Stand) {
    for (i, root) in stand.roots.iter().enumerate() {
        let dice = |k: u32| dice(stand.seed, 800 + 8 * i as u32 + k);
        let out = DVec3::new(root.way.cos(), 0., root.way.sin());
        let aside = DVec3::new(-out.z, 0., out.x);
        let (at, thick) = course(stand, i);
        let pieces = if root.again { 14 } else { 6 };
        let path: Vec<_> = (0..=pieces)
            .map(|k| at(f64::from(k) / f64::from(pieces)))
            .collect();
        let sides = if thick > 0.04 { 8 } else { 5 };
        skin.winds(&path, sides, &|_| 0., ROOT);
        // Strong ones fork.
        if thick > 0.04 && dice(2) < 0.7 {
            let from = (0.3 + 0.3 * dice(3)) * root.dives;
            let (start, r) = at(from);
            let turn = if dice(4) < 0.5 { 0.75 } else { -0.75 };
            let way = (out + turn * aside).normalize();
            let long = 0.7 * root.long.min(2. * stand.tree.dbh);
            let path: Vec<_> = (0..=4)
                .map(|k| {
                    let t = f64::from(k) / 4.;
                    let back = (start.y + 0.7 * r) * (1. - 1.8 * t);
                    let r = 0.7 * r * (1. - 0.5 * t);
                    let on = start + long * t * way + 0.25 * long * t * t * out;
                    (on.with_y(back - r), r)
                })
                .collect();
            skin.winds(&path, 6, &|_| 0., ROOT);
        }
    }
}
