//! What shows when a tree has fallen: the plate of roots and soil it tore out.
//!
//! After photographs of windthrown trees: a wall of soil in lobes along the thick roots,
//! with bays between them, and torn roots of all sizes around its rim. Spruce lifts a wide
//! flat disk, pine a deeper one with a taproot, oak and birch a ball, a palm a bunch of cords.
use super::{
    mesh::{Detail, Part, Skin, course},
    stand::{Stand, dice, hash, smooth, stem_radius},
    surface::{self, Surface},
};
use crate::{
    math::{DQuat, DVec3, Draw, PI, dvec3},
    species::Tree,
};

/// A plate, and the tree that tore it out.
#[derive(Clone, Copy, Debug)]
pub struct Plate<'a> {
    pub tree: &'a Tree,
    /// As for the [`mesh`](super::mesh) of the tree, whose roots go on in the plate.
    pub looks: u32,
    /// How wide it is at the surface and how deep in the middle, m.
    pub radius: f64,
    pub depth: f64,
    /// Light that its soil sends back, and the forest floor on it.
    pub soil: [f32; 3],
    pub floor: [f32; 3],
    /// Share of the soil that is stones.
    pub stones: f64,
}
impl<'a> Plate<'a> {
    /// In loam under needles.
    pub fn new(tree: &'a Tree, looks: u32, radius: f64, depth: f64) -> Self {
        Self {
            tree,
            looks,
            radius,
            depth,
            soil: [0.09, 0.052, 0.03],
            floor: [0.07, 0.047, 0.026],
            stones: 0.1,
        }
    }
}

/// How the roots of a species grow, by eye after photographs and the shares in `Species`.
struct Habit {
    /// How flat its plate is below: the depth falls as 1 - s to this power towards the rim.
    flat: f64,
    /// Thick roots that run out, how steeply at most, rad, and thick ones that go down.
    side: usize,
    dips: f64,
    down: usize,
    /// Whether one goes down under the stem.
    taps: bool,
}
fn habit(shape: &str) -> Habit {
    let h = |flat, side, dips, down, taps| Habit {
        flat,
        side,
        dips,
        down,
        taps,
    };
    match shape {
        "spruce" => h(4., 13, 0.10, 16, false),
        "pine" => h(2.6, 10, 0.30, 10, true),
        "birch" => h(2.2, 14, 0.75, 14, false),
        "oak" => h(2., 11, 0.8, 9, true),
        "palm" => h(2., 0, 0., 0, false),
        _ => h(2.2, 12, 0.7, 12, false),
    }
}

/// Even bumps from 0 to 1 over a plane, one a unit.
fn noise(seed: u32, x: f64, z: f64) -> f64 {
    let (i, k) = (x.floor(), z.floor());
    let ease = |t: f64| t * t * (3. - 2. * t);
    let (u, v) = (ease(x - i), ease(z - k));
    let at = |di: i32, dk: i32| {
        let cell = (i as i32 + di).wrapping_mul(7919) ^ (k as i32 + dk).wrapping_mul(104_729);
        dice(seed ^ 0x51ed, cell as u32)
    };
    let row = |dk| at(0, dk) + u * (at(1, dk) - at(0, dk));
    row(0) + v * (row(1) - row(0))
}

/// Where the soil of a plate ends.
struct Body {
    radius: f64,
    depth: f64,
    flat: f64,
    /// Ways of its thick roots, along which more soil stays.
    ridges: Vec<f64>,
    seed: u32,
}
impl Body {
    /// How near a way is to a thick root at so many metres from the stem, 0 to 1.
    fn holds(&self, a: f64, far: f64) -> f64 {
        let wide = 0.10 * self.radius + 0.10 * far;
        let near = |way: &f64| {
            let off = (a - way + PI).rem_euclid(2. * PI) - PI;
            (-(far * off / wide).powi(2)).exp()
        };
        self.ridges.iter().map(near).fold(0., f64::max)
    }
    fn rim(&self, a: f64) -> f64 {
        let (s, c) = a.sin_cos();
        let rough = |per: f64, i: u32| noise(self.seed + i, per * c + 40., per * s + 40.) - 0.5;
        let jags = 0.26 * rough(1.7, 7) + 0.20 * rough(4.3, 8) + 0.16 * rough(12., 9);
        self.radius * (0.84 + 0.10 * self.holds(a, self.radius) + jags)
    }
    /// Lumps of a third, a tenth and a thirtieth of the plate, about 0.
    fn lump(&self, x: f64, z: f64) -> f64 {
        let clods = |size: f64, i: u32| {
            noise(
                self.seed + i,
                x / (size * self.radius),
                z / (size * self.radius),
            ) - 0.5
        };
        0.40 * clods(0.30, 0) + 0.30 * clods(0.12, 1) + 0.16 * clods(0.045, 2)
    }
    /// The soil below at a way and a share of the way to the rim.
    fn under(&self, a: f64, s: f64) -> DVec3 {
        let far = s * self.rim(a);
        let (x, z) = (far * a.cos(), far * a.sin());
        // As much soil whatever the form.
        let deep = (self.flat + 2.) / (2. * self.flat) * (1. - s.powf(self.flat));
        // Its edge is as thick as the mat of roots there.
        let deep = deep.max(0.) + 0.12 * smooth(0.5, 1., s);
        let held = 1. + 0.34 * (self.holds(a, far) - 0.5) * smooth(0.15, 0.6, s);
        let y = -self.depth * (deep * held + self.lump(x, z) * (1. - 0.4 * s)).max(0.05);
        // Its wall is as rough as its floor.
        let aside = 0.35 * self.lump(x + 3.1, y + z) * smooth(0.3, 0.9, s) * (1. - s * s * s * s);
        dvec3(x * (1. + aside), y, z * (1. + aside))
    }
    /// The forest floor on it.
    fn over(&self, a: f64, s: f64) -> DVec3 {
        let far = s * self.rim(a);
        let (x, z) = (far * a.cos(), far * a.sin());
        dvec3(x, 0.05 * self.depth * self.lump(x, z) - 0.012, z)
    }
}

/// One root: its way with its radii, and whether it ends torn and not as a thread.
struct Root {
    path: Vec<(DVec3, f64)>,
    torn: bool,
}
impl Root {
    fn thick(&self) -> f64 {
        self.path[0].1
    }
}
/// All roots of a plate, the same for every detail.
struct Mat {
    draw: Draw,
    roots: Vec<Root>,
}
impl Mat {
    /// Between -0.5 and 0.5.
    fn stray(&mut self) -> f64 {
        self.draw.next() - 0.5
    }
    fn any(&mut self) -> DVec3 {
        dvec3(self.stray(), self.stray(), self.stray())
    }
    /// A root that grows on from a place, and those that leave it. `keeps` pulls it back to a
    /// way, `forks` counts down.
    fn grow(&mut self, from: DVec3, way: DVec3, thick: f64, long: f64, forks: u32) {
        // Threads need no more than a bend.
        let pieces = match thick {
            r if r > 0.012 => 9,
            r if r > 0.004 => 6,
            _ => 4,
        };
        let (mut at, mut on) = (from, way);
        let mut path = vec![(at, thick)];
        let ends = 0.45 + 0.2 * self.draw.next();
        for k in 1..=pieces {
            let t = f64::from(k) / f64::from(pieces);
            on = (on + 0.95 * self.any() + 0.20 * way).normalize_or(way);
            at += on * long / f64::from(pieces);
            let r = thick * (1. - (1. - ends) * t);
            path.push((at, r));
            if forks == 0 || self.draw.next() > 0.5 {
                continue;
            }
            // One side after the other, forwards.
            let side = on
                .cross(self.any())
                .normalize_or(on.any_orthonormal_vector());
            let turn = 0.55 + 0.7 * self.draw.next();
            let leaves = (turn.cos() * on + turn.sin() * side).normalize();
            let r = r * (0.28 + 0.34 * self.draw.next());
            let far = (0.75 * long * (1.1 - t)).min(70. * r) * (0.5 + 0.7 * self.draw.next());
            if r > 1.4 * THREAD {
                self.grow(at, leaves, r, far, forks - 1);
            }
        }
        let end = thick * ends;
        // Where it tore, a brush of thin ones is left.
        for _ in 0..if end > 0.003 { 3 } else { 1 } {
            let leaves = (on + 1.1 * self.any()).normalize_or(on);
            let far = 0.04 + 0.14 * self.draw.next();
            self.thread(at, leaves, (0.3 * end).clamp(0.0007, 0.0025), far);
        }
        self.roots.push(Root {
            path,
            torn: end > 0.0035,
        });
    }
    fn thread(&mut self, from: DVec3, way: DVec3, thick: f64, long: f64) {
        let (mut at, mut on) = (from, way);
        let mut path = vec![(at, thick)];
        for k in 1..=4 {
            // It curls, and hangs back a little.
            on = (on + 1.1 * self.any() - 0.12 * way).normalize_or(way);
            at += on * long / 4.;
            path.push((at, thick * (1. - 0.18 * f64::from(k))));
        }
        self.roots.push(Root { path, torn: false });
    }
}
/// Radius below which a root is a flat strip, m.
const THREAD: f64 = 0.0014;

fn grow(p: &Plate<'_>, stand: &Stand, habit: &Habit, body: &Body) -> Mat {
    let mut mat = Mat {
        draw: Draw(hash(p.looks, 0x9_1a7e)),
        roots: vec![],
    };
    let (wide, deep) = (p.radius, p.depth);
    let foot = stem_radius(stand, 0.);
    for (i, &a) in body.ridges.iter().enumerate() {
        let out = dvec3(a.cos(), 0., a.sin());
        if let Some(root) = stand.roots.get(i) {
            // It goes on from where the standing tree shows it last.
            let (at, _) = course(stand, i);
            let (from, r) = at(0.86);
            let from = from.min(DVec3::INFINITY.with_y(-0.6 * r));
            let far = from.with_y(0.).length();
            let level = -0.24 * deep - 0.5 * r;
            let way = (out * (wide - far).max(0.3 * wide)).with_y(level - from.y);
            let long = (wide * (1.08 + 0.3 * mat.draw.next()) - far).max(0.5 * wide);
            mat.grow(from, way.normalize(), r, long, 3);
            // The thickest fork under the soil.
            if root.swells > 0.4 {
                let turn = DQuat::from_rotation_y(0.9 * mat.stray());
                let way = turn * out - 0.35 * DVec3::Y;
                mat.grow(from, way.normalize(), 0.7 * r, 0.9 * long, 2);
            }
        } else {
            let dip = habit.dips * mat.draw.next();
            let r = foot * (0.11 + 0.20 * mat.draw.next().powi(2));
            let way = (out * dip.cos() - DVec3::Y * dip.sin()).normalize();
            let from = 0.7 * foot * out - (0.10 + 0.25 * dip) * deep * DVec3::Y;
            let long = wide * (0.8 + 0.4 * mat.draw.next()) * (1. - 0.35 * dip.sin());
            mat.grow(from, way, r, long, 3);
        }
    }
    // Sinkers break under the plate, a hand below its soil.
    for i in 0..habit.down {
        let a = i as f64 * 2.399_963 + mat.stray();
        let s = 0.12 + 0.62 * mat.draw.next().sqrt();
        let end = body.under(a, s);
        let r = foot * (0.05 + 0.10 * mat.draw.next()) * (1.1 - 0.5 * s);
        let from = end.with_y(-0.25 * deep);
        let way = (-DVec3::Y + 0.5 * s * dvec3(a.cos(), 0., a.sin())).normalize();
        let long = (from.y - end.y) + deep * (0.08 + 0.30 * mat.draw.next());
        mat.grow(from, way, r, long, 2);
    }
    if habit.taps {
        let r = foot * 0.62;
        let way = (-DVec3::Y + 0.15 * mat.any()).normalize();
        mat.grow(-0.2 * deep * DVec3::Y, way, r, 1.15 * deep, 3);
    }
    // Hundreds that the soil held, here and there on its lower side and all around its rim.
    // A palm has nothing else, all of one thickness.
    let cords = p.tree.kind.palm > 0.;
    let count = if cords { 380 } else { 190 };
    for i in 0..count {
        let a = i as f64 * 2.399_963 + 0.6 * mat.stray();
        // More towards the rim.
        let s = if i % 3 == 0 {
            0.9 + 0.1 * mat.draw.next()
        } else {
            0.1 + 0.9 * mat.draw.next().sqrt()
        };
        let foot = body.under(a, s);
        let out = dvec3(a.cos() * s, 1.15 * s * s - 1.15, a.sin() * s).normalize_or(-DVec3::Y);
        let r = if cords {
            0.0045
        } else {
            0.0016 + 0.0075 * mat.draw.next().powi(3)
        };
        let way = (out + 1.2 * mat.any()).normalize();
        let long = (0.10 + 22. * r) * (0.5 + 1.1 * mat.draw.next());
        mat.grow(
            foot - 0.25 * long * out,
            way,
            r,
            long,
            u32::from(!cords && r > 0.003),
        );
    }
    // The finest hang in tufts.
    for i in 0..340 {
        let a = i as f64 * 2.399_963 + 0.9 * mat.stray();
        let s = mat.draw.next().sqrt();
        let foot = body.under(a, s);
        let out = dvec3(a.cos() * s, 1.1 * s * s - 1.1, a.sin() * s).normalize_or(-DVec3::Y);
        for _ in 0..3 {
            let way = (out + 1.3 * mat.any()).normalize_or(out);
            let long = 0.05 + 0.16 * mat.draw.next().powi(2);
            let r = 0.0007 + 0.0008 * mat.draw.next();
            mat.thread(foot - 0.01 * out, way, r, long);
        }
    }
    // The thickest first, so that each detail has them.
    mat.roots.sort_by(|a, b| b.thick().total_cmp(&a.thick()));
    mat
}

/// A colour over the mean of what a page of bark shows, to dye it with.
fn dyes(colour: [f32; 3], page: [f32; 3], bright: f32) -> [f32; 3] {
    std::array::from_fn(|k| bright * colour[k] / page[k])
}
/// Bark of roots with soil on it, browner and darker than when it is washed.
fn earthy() -> surface::Material {
    surface::Material {
        low: [0.55, 0.72, 0.78],
        high: [0.8, 0.98, 1.05],
        ..surface::bare(Surface::Bark, "root")
    }
}
/// Mean light that the page of soil sends back.
const SOIL: [f32; 3] = [0.0507, 0.0303, 0.0187];

/// A tree's plate in the frame of the tree, foot of the stem at the origin and Y along the
/// stem. Each clod and stone on it has a `limb` of its own and may fall off by itself. The
/// soil without one, limb 0, stays to the last.
pub fn plate(p: &Plate<'_>, detail: Detail) -> Vec<Part> {
    let stand = Stand::new(p.tree, p.looks);
    let habit = habit(p.tree.kind.shape);
    let mut draw = Draw(hash(p.looks, 0x50_11));
    // The roots that the standing tree shows, and others in the widest gaps between them.
    let mut ridges: Vec<f64> = stand.roots.iter().map(|r| r.way).collect();
    if ridges.is_empty() && habit.side > 0 {
        ridges.push(2. * PI * draw.next());
    }
    while ridges.len() < habit.side {
        let mut sorted: Vec<f64> = ridges.iter().map(|a| a.rem_euclid(2. * PI)).collect();
        sorted.sort_by(f64::total_cmp);
        sorted.push(sorted[0] + 2. * PI);
        let gap = |w: &&[f64]| w[1] - w[0];
        let widest = sorted.windows(2).max_by(|a, b| gap(a).total_cmp(&gap(b)));
        let w = widest.expect("two ways at least");
        ridges.push(w[0] + (0.35 + 0.3 * draw.next()) * (w[1] - w[0]));
    }
    let body = Body {
        radius: p.radius,
        depth: p.depth,
        flat: habit.flat,
        ridges,
        seed: hash(p.looks, 0x2_50d1) as u32,
    };
    let dyed = |low, high| surface::Material {
        low,
        high,
        ..surface::bare(Surface::Soil, "soil")
    };
    // Black with rotten needles at the top, the colour of the place below.
    let humus = std::array::from_fn(|k| 0.55 * p.floor[k] + 0.12 * p.soil[k]);
    let mut soil = Skin::new(dyed(dyes(humus, SOIL, 0.8), dyes(p.soil, SOIL, 1.15)));
    let mut turf = Skin::new(dyed(dyes(p.floor, SOIL, 0.8), dyes(p.floor, SOIL, 1.2)));
    let plain = |low, high| Skin::new(surface::Material::plain(Surface::Soil, low, high));
    // With soil on them.
    let mut stone = plain([0.055, 0.042, 0.031], [0.15, 0.13, 0.108]);
    let mut leaves = plain([0.05, 0.028, 0.014], [0.24, 0.15, 0.07]);
    let (sectors, rows) = match detail {
        Detail::Near => (100, 22),
        Detail::Middle => (34, 9),
        Detail::Far | Detail::Distant => (10, 2),
    };
    sheet(&mut turf, &body, [sectors, rows.min(9)], true);
    sheet(&mut soil, &body, [sectors, rows], false);
    let lumps = match detail {
        Detail::Near => 340,
        Detail::Middle => 60,
        Detail::Far | Detail::Distant => 0,
    };
    for i in 0..lumps {
        let a = 2. * PI * draw.next();
        let s = (0.05 + 0.95 * draw.next()).sqrt();
        let size = (0.014 + 0.065 * draw.next().powi(4)) * (0.6 + 0.4 * p.radius.min(2.));
        let is_stone = draw.next() < p.stones;
        // Stones sit deeper, with the soil around them.
        let sinks = if is_stone { 0.75 } else { 0.35 };
        let at = body.under(a, s) + sinks * size * DVec3::Y;
        let skin = if is_stone { &mut stone } else { &mut soil };
        skin.tone = 0.35 + 0.65 * draw.next();
        let fine = detail == Detail::Near && size > 0.028 && !is_stone;
        lump(
            skin,
            at,
            size,
            hash(p.looks, 0x7000 + i) as u32,
            1 + i as u16,
            fine,
        );
    }

    if detail == Detail::Near {
        litter(&mut leaves, &body, 500);
    }

    let mat = grow(p, &stand, &habit, &body);
    let mut bark = Skin::new(earthy());
    let mut wood = Skin::new(surface::bare(Surface::Wood, "torn"));
    // From how thick on they show.
    let (least, most) = match detail {
        Detail::Near => (0., usize::MAX),
        Detail::Middle => (0.004, 130),
        Detail::Far | Detail::Distant => (0.012, 12),
    };
    let solid: usize = [&soil, &turf, &stone, &leaves]
        .map(Skin::triangles)
        .iter()
        .sum();
    let shown = mat.roots.iter().take_while(|r| r.thick() >= least);
    for root in shown.take(most) {
        draws(&mut bark, &mut wood, root, detail);
        // The thinnest are the first to go without.
        if solid + bark.triangles() + wood.triangles() + 200 > detail.budget() {
            break;
        }
    }
    [soil, turf, stone, leaves, bark, wood]
        .into_iter()
        .map(|s| s.part)
        .filter(|p| !p.indices.is_empty())
        .collect()
}

/// Puts faces into a part with smooth normals. Each shows its picture from the side that it
/// faces most, so that none is drawn out on a steep place.
fn put(
    skin: &mut Skin,
    places: &[DVec3],
    faces: &[[u32; 3]],
    limb: u16,
    tone: impl Fn(usize) -> f64,
) {
    let flat = |f: &[u32; 3]| {
        let [a, b, c] = f.map(|i| places[i as usize]);
        (b - a).cross(c - a)
    };
    let mut normals = vec![DVec3::ZERO; places.len()];
    for f in faces {
        let n = flat(f);
        f.iter().for_each(|&i| normals[i as usize] += n);
    }
    let mut made = std::collections::HashMap::new();
    for f in faces {
        let n = flat(f).abs();
        let side = if n.y >= n.x && n.y >= n.z {
            0
        } else if n.x >= n.z {
            1
        } else {
            2
        };
        let corners = f.map(|i| {
            *made.entry((i, side)).or_insert_with(|| {
                let p = places[i as usize];
                let uv = [[p.x, p.z], [p.z, p.y], [p.x, p.y]][side];
                let n = normals[i as usize].normalize_or(DVec3::Y);
                skin.tone = tone(i as usize);
                skin.vertex(p.to_array(), n.to_array(), uv, 0., limb, 0.)
            })
        });
        skin.face(corners[0], corners[1], corners[2]);
    }
}
/// One side of the soil, `over` its forest floor.
fn sheet(skin: &mut Skin, body: &Body, [sectors, rows]: [usize; 2], over: bool) {
    // The lower side has one row more, which closes the rim.
    let last = if over { rows } else { rows + 1 };
    let mut places = vec![];
    for i in 0..=last {
        for k in 0..sectors {
            // Every other row is turned by half a step, or lumps would lie in rays.
            let turned = if i < rows { 0.5 * (i % 2) as f64 } else { 0. };
            let a = 2. * PI * (k as f64 + turned) / sectors as f64;
            let s = (i.min(rows) as f64 / rows as f64).powf(0.8);
            places.push(if over || i > rows {
                body.over(a, s)
            } else {
                body.under(a, s)
            });
        }
    }
    let mut faces = vec![];
    for i in 0..last as u32 {
        for k in 0..sectors as u32 {
            let row = |i: u32, k: u32| i * sectors as u32 + k % sectors as u32;
            let (a, b, c, d) = (row(i, k), row(i, k + 1), row(i + 1, k), row(i + 1, k + 1));
            // Outwards on either side.
            let mut face = |a, b, c| faces.push(if over { [a, b, c] } else { [a, c, b] });
            if i > 0 {
                face(a, b, c);
            }
            face(b, d, c);
        }
    }
    put(skin, &places, &faces, 0, |i| {
        let speck = dice(body.seed, 400 + i as u32);
        // Humus reaches down a finger.
        let deep = smooth(0.02, 0.10, -places[i].y);
        if over {
            speck
        } else {
            deep * (0.45 + 0.55 * speck)
        }
    });
}
/// Dead leaves, needles and bits of bark that lie on the forest floor.
fn litter(skin: &mut Skin, body: &Body, count: u32) {
    let mut draw = Draw(hash(body.seed, 0x1177));
    for _ in 0..count {
        let at = body.over(2. * PI * draw.next(), draw.next().sqrt());
        let turn = DQuat::from_rotation_y(2. * PI * draw.next())
            * DQuat::from_rotation_x(0.9 * (draw.next() - 0.5));
        let long = 0.012 + 0.022 * draw.next();
        let wide = long * (0.12 + 0.5 * draw.next());
        skin.tone = draw.next();
        let n = turn * DVec3::Y;
        let corners = [[-1., 0.], [0., -1.], [1., 0.], [0., 1.]].map(|[x, z]: [f64; 2]| {
            let p = at + 0.012 * DVec3::Y + turn * dvec3(x * long, 0., z * wide);
            skin.vertex(p.to_array(), n.to_array(), [p.x, p.z], 0., 0, 0.)
        });
        skin.face(corners[0], corners[3], corners[1]);
        skin.face(corners[1], corners[3], corners[2]);
    }
}

/// A crumb of soil or a stone, about `size` across from its middle. A `fine` one has 80 faces.
fn lump(skin: &mut Skin, at: DVec3, size: f64, seed: u32, limb: u16, fine: bool) {
    let (corners, faces) = ball(fine);
    let mut draw = Draw(hash(seed, 1));
    let turn = DQuat::from_rotation_arc(
        DVec3::Y,
        dvec3(draw.next() - 0.5, draw.next() - 0.5, 0.3).normalize(),
    );
    let flat = dvec3(1., 0.45 + 0.4 * draw.next(), 0.6 + 0.4 * draw.next());
    // Broken faces here and there, not a ball.
    let cuts: [(DVec3, f64); 5] = std::array::from_fn(|_| {
        let way = dvec3(draw.next() - 0.5, draw.next() - 0.5, draw.next() - 0.5);
        (way.normalize_or(DVec3::Y), 0.45 + 0.4 * draw.next())
    });
    let places: Vec<DVec3> = corners
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let c = *c * (0.85 + 0.35 * dice(seed, 10 + i as u32));
            let c = cuts
                .iter()
                .fold(c, |c, (way, far)| c - (c.dot(*way) - far).max(0.) * *way);
            at + turn * (c * flat * size)
        })
        .collect();
    let tone = skin.tone;
    put(skin, &places, &faces, limb, |i| {
        (tone + 0.25 * (dice(seed, 90 + i as u32) - 0.5)).clamp(0., 1.)
    });
}
/// An icosahedron of radius 1, or with each of its faces in four.
pub(super) fn ball(fine: bool) -> (Vec<DVec3>, Vec<[u32; 3]>) {
    let g = 0.5 * (1. + 5f64.sqrt());
    let mut corners: Vec<DVec3> = [-1., 1.]
        .into_iter()
        .flat_map(|a| [-g, g].map(|b| (a, b)))
        .flat_map(|(a, b)| [dvec3(a, b, 0.), dvec3(0., a, b), dvec3(b, 0., a)])
        .map(DVec3::normalize)
        .collect();
    let near = |a: usize, b: usize| corners[a].distance(corners[b]) < 1.1;
    let mut faces = vec![];
    for a in 0..12 {
        for b in a + 1..12 {
            for c in b + 1..12 {
                if near(a, b) && near(b, c) && near(a, c) {
                    let [p, q, r] = [a, b, c].map(|i| corners[i]);
                    let out = (q - p).cross(r - p).dot(p) > 0.;
                    let f = if out { [a, b, c] } else { [a, c, b] };
                    faces.push(f.map(|i| i as u32));
                }
            }
        }
    }
    if fine {
        let mut middles = std::collections::HashMap::new();
        let mut middle = |a: u32, b: u32| {
            *middles.entry([a.min(b), a.max(b)]).or_insert_with(|| {
                corners.push((corners[a as usize] + corners[b as usize]).normalize());
                corners.len() as u32 - 1
            })
        };
        let four = |[a, b, c]: [u32; 3]| {
            let [x, y, z] = [middle(a, b), middle(b, c), middle(c, a)];
            [[a, x, z], [x, b, y], [z, y, c], [x, y, z]]
        };
        faces = faces.into_iter().flat_map(four).collect();
    }
    (corners, faces)
}

/// A single root along Y from the origin, 1 thick from its middle and 1 long, to be stretched
/// until it fits. It winds a little, and its upper end is torn.
pub fn root(looks: u32, detail: Detail) -> Vec<Part> {
    /// What it is before that, m, for its bark.
    const SIZE: [f64; 2] = [0.01, 0.5];
    let mut draw = Draw(hash(looks, 0x51_6e));
    let pieces = if detail == Detail::Near { 12 } else { 4 };
    let phase = [draw.next(), draw.next()].map(|v| 2. * PI * v);
    let path = (0..=pieces).map(|k| {
        let t = f64::from(k) / f64::from(pieces);
        let wind = |k: usize| 1.6 * SIZE[0] * ((9. * t + phase[k]).sin() - phase[k].sin());
        let r = SIZE[0] * (1.05 - 0.3 * t + 0.12 * (23. * t + phase[0]).sin());
        (dvec3(wind(0), t * SIZE[1], wind(1)), r)
    });
    let whole = Root {
        path: path.collect(),
        torn: true,
    };
    let mut bark = Skin::new(earthy());
    let mut wood = Skin::new(surface::bare(Surface::Wood, "torn"));
    draws(&mut bark, &mut wood, &whole, detail);
    let mut parts = vec![bark.part, wood.part];
    parts.retain(|p| !p.indices.is_empty());
    for v in parts.iter_mut().flat_map(|p| &mut p.vertices) {
        let [x, y, z] = v.position.map(f64::from);
        v.position = [x / SIZE[0], y / SIZE[1], z / SIZE[0]].map(|v| v as f32);
        v.hangs = v.position[1].clamp(0., 0.999);
    }
    parts
}

fn draws(bark: &mut Skin, wood: &mut Skin, root: &Root, detail: Detail) {
    let r = root.thick();
    if r <= THREAD {
        return strip(bark, &root.path);
    }
    let sides = match (detail, r) {
        (Detail::Near, r) if r > 0.035 => 9,
        (Detail::Near, r) if r > 0.012 => 6,
        (Detail::Near, r) if r > 0.005 => 4,
        _ => 3,
    };
    let every = match detail {
        Detail::Near => 1,
        Detail::Middle => 3,
        Detail::Far | Detail::Distant => 9,
    };
    let last = root.path.len() - 1;
    let path: Vec<_> = root
        .path
        .iter()
        .enumerate()
        .filter(|(k, _)| k % every == 0 || *k == last)
        .map(|(_, p)| *p)
        .collect();
    bark.winds(&path, sides, &|_| 0., 0);
    if root.torn && detail == Detail::Near {
        let (end, r) = path[path.len() - 1];
        frayed(wood, end, end - path[path.len() - 2].0, r);
    }
}
/// The pale fibres at the end of a root that tore.
fn frayed(wood: &mut Skin, at: DVec3, way: DVec3, r: f64) {
    let way = way.normalize_or(DVec3::Y);
    let side = way.any_orthonormal_vector();
    let seed = hash((at.x * 1e4) as i32 as u32, (at.z * 1e4) as i32 as u32) as u32;
    let count = if r > 0.012 { 7 } else { 3 };
    for i in 0..count {
        let roll = |k: u32| dice(seed, 8 * i + k);
        let turn = |a: f64| DQuat::from_axis_angle(way, a) * side;
        let a = f64::from(i) * 2.399_963;
        let foot = at + 0.62 * r * (f64::from(i) / f64::from(count)).sqrt() * turn(a);
        let tip = foot + r * (1.2 + 3.2 * roll(0)) * way + 0.9 * r * roll(1) * turn(a);
        wood.tone = 0.3 + 0.7 * roll(2);
        let wide = r * (0.32 + 0.2 * roll(3));
        let ring = [0., 1., 2.].map(|k| {
            let n = turn(a + 2. * PI * k / 3.);
            let p = foot - 0.3 * r * way + wide * n;
            wood.vertex(p.to_array(), n.to_array(), [p.x + p.z, p.y], 0., 0, 0.)
        });
        let p = tip.to_array();
        let tip = wood.vertex(p, way.to_array(), [p[0] + p[2], p[1]], 0., 0, 0.);
        (0..3).for_each(|k| wood.face(ring[k], ring[(k + 1) % 3], tip));
    }
}
/// A thread as a flat strip.
fn strip(skin: &mut Skin, path: &[(DVec3, f64)]) {
    let first = skin.part.vertices.len() as u32;
    let last = path.len() - 1;
    let side = (path[last].0 - path[0].0).any_orthonormal_vector();
    for (k, (p, r)) in path.iter().enumerate() {
        let on = (path[(k + 1).min(last)].0 - path[k.saturating_sub(1)].0).normalize_or(DVec3::Y);
        let across = (side - side.dot(on) * on).normalize_or(on.any_orthonormal_vector());
        let n = across.cross(on);
        for s in [-1., 1.] {
            let at = *p + s * r * across;
            let along = 0.02 * k as f64;
            skin.vertex(at.to_array(), n.to_array(), [s * r, along], 0., 0, 0.);
        }
    }
    for k in 0..last as u32 {
        let a = first + 2 * k;
        skin.face(a, a + 1, a + 2);
        skin.face(a + 1, a + 3, a + 2);
    }
}
