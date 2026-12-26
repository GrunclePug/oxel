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
use oxel_plants::{
    Species, Tree,
    forest::Drawn,
    shape::{Detail, Dress, Material, Part, Surface, Vertex, mesh, plate, wound},
    species::*,
};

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

/// A picture of `wide` by `high` metres at `scale` pixels a metre, seen level
/// from +Z. The ground is a plane at height 0, `floor` its colour.
fn draw(things: &[Thing], wide: f32, high: f32, scale: f32, floor: V) -> RgbImage {
    // From a little above, so that the ground is seen.
    look(things, [wide, high, 0.06 * high], scale, 0.07, Some(floor))
}
/// The same from `steep` radians above, with `below` metres under the place where
/// Z is 0.
fn look(
    things: &[Thing],
    [wide, high, below]: V,
    scale: f32,
    steep: f32,
    floor: Option<V>,
) -> RgbImage {
    const FINE: usize = 3;
    let (pw, ph) = ((wide * scale) as usize, ((high + below) * scale) as usize);
    let (w, h) = (pw * FINE, ph * FINE);
    let s = scale * FINE as f32;
    let (sin, cos) = steep.sin_cos();
    let seen = |p: V| {
        let y = p[1] * cos - p[2] * sin;
        ([p[0] * s, (high - y) * s], p[2] * cos + p[1] * sin)
    };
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
    let reach = wide.max(high) * 1.5 + 6.;
    let cell = shade.size as f32 / reach;
    let from_sun = |p: V| {
        let p = add(p, [-0.5 * wide, -0.4 * high, 0.]);
        let half = 0.5 * reach;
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
    let mut colour = vec![[0f32; 3]; w * h];
    let mut depth = vec![f32::MIN; w * h];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            colour[i] = [0.5, 0.66, 0.88];
            let Some(floor) = floor else { continue };
            // Where the line of sight meets the ground.
            let level = (y as f32 + 0.5) / s - high;
            let z = level / sin;
            if level > 0. {
                let p = [(x as f32 + 0.5) / s, 0., z];
                let lit = sunlit(p, 0.05);
                colour[i] =
                    [0, 1, 2].map(|k| floor[k] / 3. * (SKY[k] * 1.2 + lit * BEAM[k] * SUN[1]));
                depth[i] = z * cos;
            }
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
                let q = p.map(seen);
                fill(q.map(|q| q.0), w, h, |i, m| {
                    let z = m[0] * q[0].1 + m[1] * q[1].1 + m[2] * q[2].1;
                    if z <= depth[i] {
                        return;
                    }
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

/// A person of 1.8 m, a post with a head.
fn person(x: f32) -> Thing {
    let mut part = plate(0.3, 0.3, 1, Detail::Far).swap_remove(0);
    part.material.low = [0.45, 0.06, 0.04];
    part.material.high = part.material.low;
    part.vertices.clear();
    part.indices.clear();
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
    above(&[beside(&[summer, cold]), beside(&steps), torn()])
}

/// A torn plate on its edge, and a stump and a stem with torn ends.
fn torn() -> RgbImage {
    let fallen = |x: f32, detail| Thing {
        parts: plate(1.6, 0.9, 5, detail),
        at: [x, 1.3, 0.],
        tilt: -1.45,
        turn: 0.35,
        moves: None,
    };
    let mut things = vec![
        person(0.5),
        fallen(3., Detail::Near),
        fallen(7.2, Detail::Middle),
        fallen(11.4, Detail::Far),
    ];
    let mut back = fallen(15.6, Detail::Near);
    back.turn += std::f32::consts::PI * 0.8;
    back.parts.extend(
        mesh(&Tree::thick(&SPRUCE, 0.35), 5, Detail::Near, SUMMER)
            .into_iter()
            .take(1),
    );
    things.push(back);
    let plates = draw(&things, 18., 3.2, 40., GRASS);
    let stumps = [
        stand(vec![wound(0.5, 3)], 0.4),
        stand(vec![wound(0.25, 4)], 1.),
    ];
    beside(&[plates, draw(&stumps, 1.4, 0.7, 180., GRASS)])
}

fn main() {
    let folder = std::env::args().nth(1).expect("a folder to write to");
    let only = std::env::args().nth(2);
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
    let wanted = |name: &str| only.as_ref().is_none_or(|o| o == name);
    for kind in KINDS {
        if wanted(kind.shape) {
            save(kind.shape, sheet(kind))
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
    if wanted("torn") {
        save("torn", torn())
    }
    if wanted("shapes") {
        save("shapes", overview())
    }
}
