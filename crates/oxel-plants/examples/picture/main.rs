//! Draws trees without a graphics card, to judge their shapes.
//! `cargo run --release -p oxel-plants --example picture -- <folder>`
//! writes one sheet per species, `moved.png` with trees that fall, and
//! `shapes.png`, the overview.
mod moved;
mod pages;
use image::{
    Rgb, RgbImage,
    codecs::png::{CompressionType, FilterType, PngEncoder},
};
use oxel_ground::Location;
use oxel_plants::{
    Species, Tree,
    forest::{Drawn, LOOKS, looks},
    grove::{Cover, Grove, Layer},
    shape::{Detail, Dress, Material, Part, Plate, Surface, Vertex, mesh, plate, splinters, wound},
    species::*,
};
use rayon::prelude::*;

type V = [f32; 3];
fn add(a: V, b: V) -> V {
    [0, 1, 2].map(|k| a[k] + b[k])
}
fn mul(a: V, s: f32) -> V {
    a.map(|v| v * s)
}
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// A thing in a picture: parts, where its foot stands and how it is turned.
struct Thing {
    parts: Vec<Part>,
    at: V,
    /// About X, then about Y, radians.
    tilt: f32,
    turn: f32,
    /// A tree of a world, which says itself where each vertex is.
    moves: Option<Drawn>,
}
impl Thing {
    /// Place and normal of every vertex of a part.
    fn put(&self, part: &Part) -> Vec<[V; 2]> {
        let put = |v: &Vertex| match &self.moves {
            Some(tree) => {
                let v = tree.pose(v);
                [add(v.position, self.at), v.normal]
            }
            None => [add(self.place(v.position), self.at), self.place(v.normal)],
        };
        part.vertices.iter().map(put).collect()
    }
    fn place(&self, p: V) -> V {
        let (s, c) = self.tilt.sin_cos();
        let p = [p[0], c * p[1] - s * p[2], s * p[1] + c * p[2]];
        let (s, c) = self.turn.sin_cos();
        [c * p[0] + s * p[2], p[1], c * p[2] - s * p[0]]
    }
}

/// Towards the sun and its light, light of the sky and of the ground.
const SUN: V = [-0.5, 0.68, 0.537];
const BEAM: V = [2.9, 2.65, 2.25];
const SKY: V = [0.62, 0.75, 0.98];
const GROUND: V = [0.26, 0.24, 0.19];

/// Depths on a grid of `size` cells over a square.
struct Map {
    size: usize,
    near: Vec<f32>,
}
/// Calls back for every cell a triangle covers, with the shares of its
/// corners.
fn fill(p: [[f32; 2]; 3], w: usize, h: usize, mut put: impl FnMut(usize, V)) {
    let [a, b, c] = p;
    let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    if area.abs() < 1e-9 {
        return;
    }
    let range = |k: usize, most: usize| {
        let v = p.map(|q| q[k]);
        let low = v.iter().copied().fold(f32::MAX, f32::min).floor().max(0.) as usize;
        let high = v.iter().copied().fold(f32::MIN, f32::max).ceil().max(0.) as usize;
        low..high.min(most)
    };
    for y in range(1, h) {
        for x in range(0, w) {
            let q = [x as f32 + 0.5, y as f32 + 0.5];
            let u = ((q[0] - a[0]) * (c[1] - a[1]) - (q[1] - a[1]) * (c[0] - a[0])) / area;
            let v = ((b[0] - a[0]) * (q[1] - a[1]) - (b[1] - a[1]) * (q[0] - a[0])) / area;
            if u >= 0. && v >= 0. && u + v <= 1. {
                put(y * w + x, [1. - u - v, u, v])
            }
        }
    }
}

/// A place on a page between the three of a triangle.
fn across_face(uv: [[f32; 2]; 3], m: V) -> [f32; 2] {
    [0, 1].map(|k| m[0] * uv[0][k] + m[1] * uv[1][k] + m[2] * uv[2][k])
}

type Seen = ([f32; 2], f32, f32);
/// Where a picture is taken from.
struct Eye {
    /// Pixels across and up.
    size: [usize; 2],
    /// A place on the picture, one over its depth, and how near it is. None is behind the eye.
    sees: Box<dyn Fn(V) -> Option<Seen> + Sync>,
    /// The place of the ground at a pixel.
    ground: Box<dyn Fn([f32; 2]) -> Option<V> + Sync>,
    /// The middle of what is seen and how far around it things throw their shade, m.
    middle: V,
    reach: f32,
}
const FINE: usize = 3;
impl Eye {
    /// Level lines, `wide` by `high` metres at `scale` pixels a metre from +Z and `steep`
    /// radians above, with `below` metres under the place where Z is 0.
    fn afar([wide, high, below]: V, scale: f32, steep: f32, floor: bool) -> Self {
        let size = [wide, high + below].map(|v| (v * scale) as usize);
        let s = scale * FINE as f32;
        let (sin, cos) = steep.sin_cos();
        Self {
            size,
            sees: Box::new(move |p| {
                let y = p[1] * cos - p[2] * sin;
                Some(([p[0] * s, (high - y) * s], 1., p[2] * cos + p[1] * sin))
            }),
            ground: Box::new(move |[x, y]| {
                let level = y / s - high;
                (floor && level > 0.).then_some([x / s, 0., level / sin])
            }),
            middle: [0.5 * wide, 0.4 * high, 0.],
            reach: wide.max(high) * 1.5 + 6.,
        }
    }
    /// As a person sees it who stands at `from` and looks at `to`, `wide` over `far` across.
    fn near(from: V, to: V, wide: f32, size: [usize; 2], reach: f32) -> Self {
        let less = |a: V, b: V| add(a, mul(b, -1.));
        let unit = |a: V| mul(a, 1. / dot(a, a).sqrt());
        let on = unit(less(to, from));
        let right = unit([-on[2], 0., on[0]]);
        let up = [
            right[1] * on[2] - right[2] * on[1],
            right[2] * on[0] - right[0] * on[2],
            right[0] * on[1] - right[1] * on[0],
        ];
        let half = size.map(|v| 0.5 * (v * FINE) as f32);
        let s = 2. * half[0] / wide;
        Self {
            size,
            sees: Box::new(move |p| {
                let p = less(p, from);
                let far = dot(p, on);
                (far > 0.1).then(|| {
                    let at = [
                        half[0] + s * dot(p, right) / far,
                        half[1] - s * dot(p, up) / far,
                    ];
                    (at, 1. / far, 1. / far)
                })
            }),
            ground: Box::new(move |[x, y]| {
                let way = add(
                    on,
                    add(mul(right, (x - half[0]) / s), mul(up, (half[1] - y) / s)),
                );
                (way[1] < -1e-3).then(|| add(from, mul(way, -from[1] / way[1])))
            }),
            middle: to,
            reach,
        }
    }
}

/// A picture of `wide` by `high` metres at `scale` pixels a metre, seen level
/// from +Z. The ground is a plane at height 0, `floor` its colour.
fn draw(things: &[Thing], wide: f32, high: f32, scale: f32, floor: V) -> RgbImage {
    // From a little above, so that the ground is seen.
    look(
        things,
        &Eye::afar([wide, high, 0.06 * high], scale, 0.07, true),
        floor,
    )
}
fn look(things: &[Thing], eye: &Eye, floor: V) -> RgbImage {
    let [pw, ph] = eye.size;
    let (w, h) = (pw * FINE, ph * FINE);
    // Two directions square to the sun.
    let across = [0.731, 0., 0.682];
    let along = [
        across[1] * SUN[2] - across[2] * SUN[1],
        across[2] * SUN[0] - across[0] * SUN[2],
        across[0] * SUN[1] - across[1] * SUN[0],
    ];
    let mut shade = Map {
        size: 3000,
        near: vec![f32::MIN; 3000 * 3000],
    };
    let cell = shade.size as f32 / eye.reach;
    let from_sun = |p: V| {
        let p = add(p, mul(eye.middle, -1.));
        let half = 0.5 * eye.reach;
        (
            [
                (dot(p, across) + half) * cell,
                (dot(p, along) + half) * cell,
            ],
            dot(p, SUN),
        )
    };
    for t in things {
        for part in &t.parts {
            let put = t.put(part);
            for f in part.indices.chunks(3) {
                let p = [0, 1, 2].map(|k| from_sun(put[f[k] as usize][0]));
                let uv = [0, 1, 2].map(|k| part.vertices[f[k] as usize].uv);
                fill(p.map(|p| p.0), shade.size, shade.size, |i, m| {
                    if !pages::covers(&part.material, across_face(uv, m)) {
                        return;
                    }
                    let z = m[0] * p[0].1 + m[1] * p[1].1 + m[2] * p[2].1;
                    shade.near[i] = shade.near[i].max(z)
                });
            }
        }
    }
    // How much of the sun reaches a place, softened over a few cells.
    let sunlit = |p: V, slack: f32| {
        let (c, z) = from_sun(p);
        let mut lit = 0.;
        for dy in -2..=2i32 {
            for dx in -2..=2i32 {
                let x = (c[0] as i32 + 2 * dx).clamp(0, shade.size as i32 - 1) as usize;
                let y = (c[1] as i32 + 2 * dy).clamp(0, shade.size as i32 - 1) as usize;
                if shade.near[y * shade.size + x] < z + slack {
                    lit += 1. / 25.
                }
            }
        }
        lit
    };
    const AIR: V = [0.5, 0.66, 0.88];
    let mut colour = vec![AIR; w * h];
    let mut depth = vec![f32::MIN; w * h];
    for y in 0..h {
        for x in 0..w {
            // Where the line of sight meets the ground.
            let Some(p) = (eye.ground)([x as f32 + 0.5, y as f32 + 0.5]) else {
                continue;
            };
            let Some((_, _, near)) = (eye.sees)(p) else {
                continue;
            };
            let i = y * w + x;
            let lit = sunlit(p, 0.05);
            colour[i] = [0, 1, 2].map(|k| floor[k] / 3. * (SKY[k] * 1.2 + lit * BEAM[k] * SUN[1]));
            depth[i] = near;
        }
    }
    let light = |m: &Material, v: &Vertex, p: V, n: V| {
        let base = pages::colour(m, v);
        let leaf = matches!(m.surface, Surface::Leaf | Surface::Twigs | Surface::Snow);
        let facing = dot(n, SUN);
        // A crown lets some light round its edge.
        let direct = if leaf {
            ((facing + 0.3) / 1.3).max(0.) + 0.35 * m.through * (-facing).max(0.)
        } else {
            facing.max(0.)
        };
        let slack = if leaf { 0.35 } else { 0.06 };
        let direct = direct * sunlit(p, slack);
        let sky = 0.5 + 0.5 * n[1];
        [0, 1, 2].map(|k| {
            let around = SKY[k] * sky + GROUND[k] * (1. - sky);
            base[k] / 3. * (around * 1.35 + direct * BEAM[k] * 1.15)
        })
    };
    for t in things {
        for part in &t.parts {
            let put = t.put(part);
            for f in part.indices.chunks(3) {
                let v = [0, 1, 2].map(|k| part.vertices[f[k] as usize]);
                let [p, normals] = [0, 1].map(|i| [0, 1, 2].map(|k| put[f[k] as usize][i]));
                let [Some(a), Some(b), Some(c)] = p.map(&eye.sees) else {
                    continue;
                };
                let q = [a, b, c];
                fill(q.map(|q| q.0), w, h, |i, m| {
                    let z = m[0] * q[0].2 + m[1] * q[1].2 + m[2] * q[2].2;
                    if z <= depth[i] {
                        return;
                    }
                    // Shares on the face, not on the picture of it.
                    let m = [0, 1, 2].map(|k| m[k] * q[k].1);
                    let m = mul(m, 1. / (m[0] + m[1] + m[2]));
                    let uv = across_face(v.map(|v| v.uv), m);
                    if !pages::covers(&part.material, uv) {
                        return;
                    }
                    depth[i] = z;
                    let mix =
                        |a: [V; 3]| add(add(mul(a[0], m[0]), mul(a[1], m[1])), mul(a[2], m[2]));
                    let n = mix(normals);
                    let n = mul(n, 1. / dot(n, n).sqrt().max(1e-6));
                    let at = Vertex {
                        position: mix(v.map(|v| v.position)),
                        uv,
                        ..v[0]
                    };
                    colour[i] = light(&part.material, &at, mix(p), n)
                });
            }
        }
    }
    RgbImage::from_fn(pw as u32, ph as u32, |x, y| {
        let mut sum = [0.; 3];
        for dy in 0..FINE {
            for dx in 0..FINE {
                let i = (y as usize * FINE + dy) * w + x as usize * FINE + dx;
                sum = add(sum, colour[i])
            }
        }
        let bright = 1.25 / (FINE * FINE) as f32;
        Rgb(sum.map(|c| {
            let c = c * bright;
            // Whites roll off instead of clipping.
            let c = c * (1. + c / 6.) / (1. + c * 0.75);
            (255. * c.clamp(0., 1.).powf(1. / 2.2)) as u8
        }))
    })
}

/// One tree as one sees it who walks up to it: its foot, its bark at the height of the
/// breast, the lowest limbs, the top, and all of it.
fn heights(tree: Tree, seed: u32, dress: Dress, floor: V) -> RgbImage {
    let things = [stand(mesh(&tree, seed, Detail::Near, dress), 0.)];
    let high = tree.height as f32;
    let base = tree.crown_base().max(1.5).min(0.8 * tree.height) as f32;
    let thick = tree.dbh as f32;
    let views = [
        ([1.6 + 4. * thick, 1.7, 1.2], [0., 0.3, 0.], 9.),
        ([0.75 + 1.6 * thick, 1.6, 0.5], [0., 1.35, 0.], 9.),
        ([4.5, base - 0.5, 3.5], [0., base + 0.8, 0.], 14.),
        ([4., high - 1., 3.], [0., high - 1.6, 0.], 14.),
        (
            [0.9 * high, 1.7, 0.9 * high],
            [0., 0.48 * high, 0.],
            1.6 * high,
        ),
    ];
    let taken: Vec<_> = views
        .par_iter()
        .map(|&(from, to, reach)| {
            look(
                &things,
                &Eye::near(from, to, 1.05, [430, 430], reach),
                floor,
            )
        })
        .collect();
    beside(&taken)
}
/// Every species, young, middle and old in a stand and one in the open, at every height.
fn all_heights(kind: &'static Species, dress: Dress, floor: V) -> RgbImage {
    let [young, middle, old] = years(kind);
    let trees = [
        Tree::lit(kind, young, 0.5),
        Tree::lit(kind, middle, 0.),
        Tree::lit(kind, old, 0.),
        Tree::lit(kind, middle, 1.),
    ];
    let rows: Vec<_> = trees
        .par_iter()
        .map(|&t| heights(t, 7, dress, floor))
        .collect();
    above(&rows)
}

/// A wood as one sees it who walks in it: giants, the main storey, thin ones, saplings.
fn walk(at: [f32; 3], turn: f32, dress: Dress, floor: V) -> RgbImage {
    let mixed = |_: Location| {
        let layer = |mix, stems, years, even, open, dead| Layer {
            even,
            open,
            dead,
            ..Layer::new(mix, stems, years)
        };
        let common = || vec![(&SPRUCE, 1.), (&PINE, 0.8), (&BIRCH, 0.9), (&OAK, 0.35)];
        Some(Cover::of([
            layer(
                vec![(&OAK, 1.), (&PINE, 1.), (&SPRUCE, 0.5)],
                14.,
                170.,
                0.7,
                0.3,
                0.1,
            ),
            layer(common(), 260., 62., 0.45, 0.1, 0.06),
            layer(
                vec![(&SPRUCE, 1.), (&BIRCH, 0.7), (&OAK, 0.4)],
                130.,
                28.,
                0.2,
                0.,
                0.15,
            ),
            layer(vec![(&HAZEL, 1.)], 60., 14., 0.1, 0., 0.),
            layer(
                vec![(&SPRUCE, 1.), (&BIRCH, 0.4), (&OAK, 0.3)],
                300.,
                7.,
                0.,
                1.,
                0.,
            ),
        ]))
    };
    let grove = Grove::new(5, mixed);
    let from = Location::ZERO;
    let stems: Vec<_> = (-2..3)
        .flat_map(|x| (-2..3).map(move |z| [x, z]))
        .flat_map(|t| grove.stand(t))
        .collect();
    let on = [turn.sin(), 0., -turn.cos()];
    let things: Vec<_> = stems
        .par_iter()
        .filter_map(|s| {
            let p = s.at.relative_to(from).map(|v| v as f32);
            let off = add(p, mul(at, -1.));
            let far = off[0].hypot(off[2]);
            let ahead = dot(off, on);
            if far > 85. || ahead < -14. || far < 1.2 {
                return None;
            }
            let detail = if far < 28. {
                Detail::Near
            } else {
                Detail::Middle
            };
            Some(Thing {
                parts: mesh(&s.tree, looks(s.seed), detail, dress),
                at: p,
                tilt: 0.,
                turn: s.yaw as f32,
                moves: None,
            })
        })
        .collect();
    println!("{} trees in sight", things.len());
    let to = add(at, mul([on[0], 0.06, on[2]], 14.));
    look(&things, &Eye::near(at, to, 1.4, [1280, 720], 60.), floor)
}

/// Something bare of a colour, without any corners yet.
fn blank(colour: V) -> Part {
    let mut part = wound(1., 1);
    part.material.pages = None;
    (part.material.low, part.material.high) = (colour, colour);
    part.vertices.clear();
    part.indices.clear();
    part
}
/// A person of 1.8 m, a post with a head.
fn person(x: f32) -> Thing {
    let mut part = blank([0.45, 0.06, 0.04]);
    for (low, high, r) in [(0., 0.85, 0.13), (0.85, 1.5, 0.21), (1.55, 1.8, 0.11)] {
        let first = part.vertices.len() as u32;
        for k in 0..=12 {
            let a = k as f32 / 12. * std::f32::consts::TAU;
            for y in [low, high] {
                part.vertices.push(Vertex {
                    position: [r * a.cos(), y, r * a.sin()],
                    normal: [a.cos(), 0., a.sin()],
                    ..Vertex::default()
                })
            }
        }
        for k in 0..12 {
            let a = first + 2 * k;
            part.indices.extend([a, a + 1, a + 2, a + 1, a + 3, a + 2])
        }
    }
    Thing {
        parts: vec![part],
        at: [x, 0., 1.],
        tilt: 0.,
        turn: 0.,
        moves: None,
    }
}
fn stand(parts: Vec<Part>, x: f32) -> Thing {
    Thing {
        parts,
        at: [x, 0., 0.],
        tilt: 0.,
        turn: 0.,
        moves: None,
    }
}

const GRASS: V = [0.16, 0.19, 0.09];
/// Fallen needles.
const LITTER: V = [0.13, 0.095, 0.055];
const WHITE: V = [0.85, 0.88, 0.93];
const SUMMER: Dress = Dress {
    leaves: 1.,
    snow: 0.,
};
const KINDS: [&Species; 6] = [&SPRUCE, &PINE, &BIRCH, &OAK, &HAZEL, &PALM];
/// Years of three sizes, and of the one that is looked at closely.
fn years(kind: &Species) -> [f64; 3] {
    match kind.shape {
        "palm" => [5., 16., 40.],
        "hazel" => [5., 12., 30.],
        "birch" => [10., 25., 60.],
        _ => [15., 40., 100.],
    }
}
fn green(kind: &Species) -> bool {
    matches!(kind.shape, "spruce" | "pine" | "palm")
}

/// Trees and people in a row, each in as much room as it needs.
fn row(trees: &[(Tree, u32, Dress)], scale: f32, detail: Detail, floor: V) -> RgbImage {
    let mut things = vec![person(1.)];
    let mut x = 1.8;
    let mut high = 3f32;
    for &(tree, seed, dress) in trees {
        let half = 0.6 * tree.crown_width() as f32 + 0.3;
        things.push(stand(mesh(&tree, seed, detail, dress), x + half));
        x += 2. * half;
        high = high.max(1.07 * tree.height as f32 + dress.snow);
    }
    draw(&things, x, high, scale, floor)
}

/// Pictures side by side on their lower edges, or one above the other.
fn beside(pictures: &[RgbImage]) -> RgbImage {
    let w = pictures.iter().map(|p| p.width() + 6).sum();
    let h = pictures.iter().map(|p| p.height()).max().unwrap_or(1);
    let mut all = RgbImage::from_pixel(w, h, Rgb([255; 3]));
    let mut x = 0;
    for p in pictures {
        image::imageops::replace(&mut all, p, x, (h - p.height()) as i64);
        x += p.width() as i64 + 6;
    }
    all
}
fn above(pictures: &[RgbImage]) -> RgbImage {
    let w = pictures.iter().map(|p| p.width()).max().unwrap_or(1);
    let h = pictures.iter().map(|p| p.height() + 6).sum();
    let mut all = RgbImage::from_pixel(w, h, Rgb([255; 3]));
    let mut y = 0;
    for p in pictures {
        image::imageops::replace(&mut all, p, 0, y);
        y += p.height() as i64 + 6;
    }
    all
}

/// Three sizes, the three details at the size at which they are used, winter,
/// snow and a dead tree.
fn sheet(kind: &'static Species) -> RgbImage {
    let ages = years(kind).map(|y| Tree::aged(kind, y));
    let big = ages[2];
    let scale = 640. / big.height as f32;
    let sizes = row(&ages.map(|t| (t, 7, SUMMER)), scale, Detail::Near, GRASS);
    // A screen of 1080 lines that sees 60 degrees has 935 pixels a metre at 1 m.
    let used = [
        (Detail::Near, 30.),
        (Detail::Middle, 30.),
        (Detail::Middle, 150.),
        (Detail::Far, 150.),
        (Detail::Far, 300.),
    ]
    .map(|(d, far)| row(&[(big, 7, SUMMER)], 935. / far, d, GRASS));
    let snow = Dress {
        leaves: if green(kind) { 1. } else { 0. },
        snow: 0.15,
    };
    let bare = Dress {
        leaves: 0.,
        snow: 0.,
    };
    let mut cold = vec![
        (ages[1], 3, snow),
        (big, 7, snow),
        (big.died(4.), 7, SUMMER),
    ];
    if !green(kind) {
        cold.insert(0, (big, 7, bare))
    }
    let cold = row(&cold, 0.8 * scale, Detail::Near, WHITE);
    above(&[sizes, beside(&used), cold])
}

/// Everything on one small sheet: summer, winter, and near, middle and far at
/// the distance at which one takes over from the other.
fn overview() -> RgbImage {
    let old = KINDS.map(|k| Tree::aged(k, years(k)[2]));
    let summer = row(&old.map(|t| (t, 7, SUMMER)), 14., Detail::Near, GRASS);
    let [spruce, pine, birch, oak, hazel, _] = old;
    let dress = |leaves, snow| Dress { leaves, snow };
    let cold = [
        (spruce, 7, dress(1., 0.15)),
        (pine, 7, dress(1., 0.15)),
        (birch, 7, dress(0., 0.)),
        (oak, 7, dress(0., 0.15)),
        (hazel, 7, dress(0., 0.)),
        (spruce.died(6.), 4, SUMMER),
    ];
    let cold = row(&cold, 14., Detail::Near, WHITE);
    let steps = [spruce, birch, oak].map(|t| {
        let at = |detail, far: f32| row(&[(t, 7, SUMMER)], 935. / far, detail, GRASS);
        beside(&[
            at(Detail::Near, 70.),
            at(Detail::Middle, 70.),
            at(Detail::Middle, 150.),
            at(Detail::Far, 150.),
        ])
    });
    above(&[beside(&[summer, cold]), beside(&steps), torn(&PINE)])
}

/// The plates of a species from below, from the side and from above, close by, in the coarser
/// detail, and bare after rain has washed it.
fn plates(kind: &'static Species) -> RgbImage {
    let tree = Tree::thick(kind, 0.32);
    let (radius, depth) = (1.10, 0.68);
    let fallen = |turn: f32, detail, kept: f32| {
        let mut parts = plate(&Plate::new(&tree, 7, radius, depth), detail);
        // As the game shows soil that was washed off.
        for part in parts
            .iter_mut()
            .filter(|p| p.material.surface == Surface::Soil)
        {
            for v in part.vertices.iter_mut() {
                let gone = v.limb > 0 && f32::from(v.limb % 97) / 97. > kept;
                let size = if v.limb == 0 {
                    kept.cbrt()
                } else {
                    f32::from(!gone)
                };
                v.position = mul(v.position, size);
            }
        }
        // Its stem and the roots that the standing tree shows.
        parts.extend(
            mesh(&tree, 7, detail, SUMMER)
                .into_iter()
                .take(1)
                .map(|mut p| {
                    let low =
                        |f: &&[u32]| f.iter().all(|&i| p.vertices[i as usize].position[1] < 4.);
                    p.indices = p.indices.chunks(3).filter(low).flatten().copied().collect();
                    p
                }),
        );
        Thing {
            parts,
            at: [0., 1.05, 0.],
            tilt: -1.45,
            turn,
            moves: None,
        }
    };
    let views = [
        (0.35, Detail::Near, 3.4, 1.),
        (1.5, Detail::Near, 3.4, 1.),
        (2.5, Detail::Near, 3.4, 1.),
        (0.35, Detail::Near, 1.5, 1.),
        (0.35, Detail::Middle, 3.4, 1.),
        (0.9, Detail::Near, 3.4, 0.05),
    ];
    let taken: Vec<_> = views
        .par_iter()
        .map(|&(turn, detail, far, kept)| {
            let from = [0.15 * far, 1.5, 0.97 * far];
            let to = [0., if far < 2. { 1.4 } else { 1. }, 0.];
            let eye = Eye::near(from, to, 0.95, [640, 560], 9.);
            look(&[fallen(turn, detail, kept)], &eye, LITTER)
        })
        .collect();
    above(&[beside(&taken[..3]), beside(&taken[3..])])
}
/// The broken stems of a species: stump and top, 0.3 m thick, and one that died long ago.
fn torn(kind: &'static Species) -> RgbImage {
    let end = |x: f32, dead: bool, looks: u32, thick: f32, long: f32, up: bool| {
        let mut parts = splinters(kind, dead, true, looks, Detail::Near);
        let mut tree = Tree::thick(kind, 0.3);
        if dead {
            tree = tree.died(12.);
        }
        // A piece of stem under it.
        let stem = &mesh(&tree, 7, Detail::Near, SUMMER)[0];
        let mut stem = stem.clone();
        for v in &mut stem.vertices {
            let y = v.position[1].min(1.1);
            let far = thick * 0.5 / v.position[0].hypot(v.position[2]).max(1e-3);
            let far = if v.position[1] > 1.1 {
                far.min(1.)
            } else {
                far
            };
            v.position = [v.position[0] * far, y - 1.1, v.position[2] * far];
        }
        for v in parts.iter_mut().flat_map(|p| &mut p.vertices) {
            let [x, y, z] = v.position;
            v.position = [x * thick, y * long, z * thick];
        }
        parts.push(stem);
        Thing {
            parts,
            at: [x, if up { 0.8 } else { 0.35 }, 0.],
            tilt: if up { 0. } else { 1.35 },
            turn: 0.5,
            moves: None,
        }
    };
    let things = [
        end(-0.75, false, 3, 0.3, 0.75, true),
        end(0.1, false, 4, 0.3, 0.6, false),
        end(0.85, true, 5, 0.3, 0.12, true),
    ];
    let eye = |from| Eye::near(from, [0.05, 0.95, 0.], 1.05, [760, 560], 6.);
    beside(&[
        look(&things, &eye([0.3, 1.7, 2.6]), LITTER),
        look(&things, &eye([-1.4, 2.1, 1.7]), LITTER),
    ])
}

fn main() {
    let folder = std::env::args().nth(1).expect("a folder to write to");
    let only: Vec<String> = std::env::args().skip(2).collect();
    let folder = std::path::Path::new(&folder);
    let save = |name: &str, picture: RgbImage| {
        let path = folder.join(name.to_owned() + ".png");
        let file = std::fs::File::create(&path).expect("a file");
        // Steps of four that nobody sees make a much smaller file.
        let mut picture = picture;
        picture.iter_mut().for_each(|v| *v = *v / 4 * 4 + 2);
        let best = PngEncoder::new_with_quality(
            std::io::BufWriter::new(file),
            CompressionType::Best,
            FilterType::NoFilter,
        );
        picture.write_with_encoder(best).expect("write a picture");
        println!("{}", path.display());
    };
    let wanted = |name: &str| only.is_empty() || only.iter().any(|o| o == name);
    for kind in KINDS {
        if wanted(kind.shape) {
            save(kind.shape, sheet(kind))
        }
    }
    let sheets: Vec<_> = KINDS
        .into_par_iter()
        .map(|kind| (format!("{}-heights", kind.shape), kind))
        .filter(|(name, _)| wanted(name))
        .map(|(name, kind)| (name, all_heights(kind, SUMMER, GRASS)))
        .collect();
    sheets
        .into_iter()
        .for_each(|(name, picture)| save(&name, picture));
    let snowed = Dress {
        leaves: 1.,
        snow: 0.12,
    };
    if wanted("snow-heights") {
        let trees = [
            Tree::lit(&SPRUCE, 45., 0.),
            Tree::lit(&SPRUCE, 30., 1.),
            Tree::lit(&PINE, 60., 0.),
        ];
        save(
            "snow-heights",
            above(&trees.map(|t| heights(t, 7, snowed, WHITE))),
        );
    }
    for (name, at, turn) in [
        ("walk", [3., 1.7, 3.], 0.5),
        ("walk-far", [-12., 1.7, 20.], 2.6),
    ] {
        if wanted(name) {
            save(name, walk(at, turn, SUMMER, LITTER))
        }
    }
    if wanted("moved") {
        save("moved", moved::strips())
    }
    // As from ten metres away.
    if wanted("close") {
        let middle = KINDS.map(|k| (Tree::aged(k, 0.8 * years(k)[1]), 7, SUMMER));
        save("close", row(&middle, 90., Detail::Near, GRASS))
    }
    for kind in KINDS {
        let name = format!("plate-{}", kind.shape);
        if wanted(&name) {
            save(&name, plates(kind))
        }
    }
    let sheets: Vec<_> = KINDS
        .into_par_iter()
        .map(|kind| (format!("torn-{}", kind.shape), kind))
        .filter(|(name, _)| wanted(name))
        .map(|(name, kind)| (name, torn(kind)))
        .collect();
    sheets
        .into_iter()
        .for_each(|(name, picture)| save(&name, picture));
    // The looks that trees of one size have, the forked and the crooked one last.
    if wanted("looks") {
        let of = |kind: &'static Species| {
            let tree = Tree::aged(kind, years(kind)[1].max(45.));
            let all: Vec<_> = (0..LOOKS).map(|k| (tree, k, SUMMER)).collect();
            row(&all, 420. / tree.height as f32, Detail::Near, GRASS)
        };
        save("looks", above(&[&PINE, &BIRCH, &SPRUCE, &OAK].map(of)));
    }
    // Dead ones: with its twigs, without its top, and that from afar.
    if wanted("dead") {
        let of = |kind: &'static Species| {
            let whole = Tree::aged(kind, years(kind)[1].max(60.));
            let dead = |dead, tree: Tree| Tree { dead, ..tree };
            let near = [
                (dead(2., whole), 0, SUMMER),
                (dead(7., whole.snapped(0.6)), 1, SUMMER),
                (dead(14., whole.snapped(0.4)), 2, SUMMER),
            ];
            let row = |detail| row(&near, 300. / whole.height as f32, detail, GRASS);
            above(&[Detail::Near, Detail::Middle, Detail::Far].map(row))
        };
        for (name, kind) in [
            ("dead-oak", &OAK),
            ("dead-pine", &PINE),
            ("dead-birch", &BIRCH),
        ] {
            save(name, of(kind));
        }
    }
    if wanted("shapes") {
        save("shapes", overview())
    }
}
