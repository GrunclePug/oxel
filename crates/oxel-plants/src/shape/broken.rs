//! The end of a stem: sawn, or torn along its grain.
//!
//! Wood is thirty times stronger along its fibres than across them, so a bent stem splits
//! along them before it parts. Its ends are bundles of flat splinters, long on the side that
//! was in tension and crushed on the other. How long differs: green pine and spruce tear far,
//! birch hangs together by its bark, the wide pores of oak let go soon, and dead wood snaps
//! like a carrot.
use super::{
    foliage::UP,
    mesh::{Detail, Part, Skin},
    pictures::BARK,
    stand::{dice, hash, smooth},
    surface::{self, Surface},
};
use crate::{
    bits::Kind,
    math::{DVec3, Draw, PI, dvec3},
    species::{Species, Tree},
};

/// The end of a stem that a saw left, `diameter` thick, looking up Y from the
/// origin.
pub fn sawn(diameter: f64) -> Part {
    let mut wood = Skin::new(surface::bare(Surface::Rings, "sawn"));
    const ROUND: u32 = 14;
    // The picture has one end that fills it.
    let wide = wood
        .part
        .material
        .pages
        .map_or(1., |p| f64::from(BARK[usize::from(p[0])].metres));
    let middle = wood.vertex([0.; 3], UP, [0.5 * wide; 2], 0., 0, 0.);
    for k in 0..ROUND {
        let (s, c) = (2. * PI * f64::from(k) / f64::from(ROUND)).sin_cos();
        let r = 0.5 * diameter;
        let on = [c, s].map(|v| 0.5 * wide * (1. + 0.98 * v));
        wood.vertex([r * c, 0., r * s], UP, on, 0., 0, 0.);
    }
    for k in 0..ROUND {
        wood.face(middle, middle + 1 + (k + 1) % ROUND, middle + 1 + k);
    }
    wood.part
}

/// How the wood of a species comes apart, by eye after photographs of snapped trees.
struct Grain {
    /// Splinters near the eye, and how wide they are over the stem.
    count: u32,
    wide: f64,
    /// Share of the length that those on the crushed side have.
    crushed: f64,
    /// How uneven they are: 0 all alike.
    ragged: f64,
    /// Strips of bark that peel off, and their length over that of the splinters.
    strips: u32,
    peels: f64,
}
fn grain(kind: &Species, dead: bool) -> Grain {
    let g = |count, wide, crushed, ragged, strips, peels| Grain {
        count,
        wide,
        crushed,
        ragged,
        strips,
        peels,
    };
    match kind.shape {
        _ if dead => g(26, 0.24, 0.7, 0.35, 0, 0.),
        "spruce" => g(84, 0.085, 0.16, 0.9, 5, 0.6),
        "pine" => g(76, 0.095, 0.2, 0.9, 4, 0.5),
        "birch" => g(64, 0.10, 0.25, 0.75, 9, 1.25),
        "oak" => g(52, 0.13, 0.4, 0.6, 4, 0.5),
        "palm" => g(150, 0.045, 0.3, 0.8, 0, 0.),
        _ => g(60, 0.09, 0.3, 0.8, 5, 0.7),
    }
}
/// The bark at the foot of a stem or above it, without what changes with the height.
fn bark(kind: &Species, dead: bool, foot: bool) -> surface::Material {
    let [bark, ..] = surface::of(kind.shape, 10., dead);
    surface::Material {
        pages: bark.pages.map(|two| [two[usize::from(!foot)]; 2]),
        turns: [0., 1.],
        moss: 0.,
        ..bark
    }
}
/// Whether a stem has the bark of its foot at a height, m.
pub fn is_foot(tree: &Tree, height: f64) -> bool {
    let [bark, ..] = surface::of(tree.kind.shape, tree.height, tree.dead > 0.);
    let [from, to] = bark.turns.map(f64::from);
    height < 0.5 * (from + to)
}
/// The torn end of a stem 1 thick, whose longest splinters rise to 1 above the origin, where
/// its bark ends. To be stretched until it fits, across and up. It looks up Y. Its bark is that
/// of the `foot` of a stem or that above.
pub fn splinters(kind: &Species, dead: bool, foot: bool, looks: u32, detail: Detail) -> Vec<Part> {
    let grain = grain(kind, dead);
    let mut wood = Skin::new(surface::bare(Surface::Wood, "torn"));
    let mut bark = Skin::new(bark(kind, dead, foot));
    let mut draw = Draw(hash(looks, 0x5_9117));
    let tension = 2. * PI * draw.next();
    // How far it splits at a place across, 0 to 1.
    let long = |x: f64, z: f64| {
        let side = (x * tension.cos() + z * tension.sin()) / 0.5;
        grain.crushed + (1. - grain.crushed) * smooth(-0.7, 0.9, side)
    };
    // A rough floor that nobody sees through, between and below the splinters.
    const ROUND: usize = 16;
    let floor = |ring: usize, k: usize| {
        let a = 2. * PI * (k % ROUND) as f64 / ROUND as f64;
        let far = [0., 0.27, 0.49][ring];
        let (x, z) = (far * a.cos(), far * a.sin());
        let own = dice(looks, 40 + (ring * ROUND + k % ROUND * ring.min(1)) as u32);
        dvec3(x, 0.30 * long(x, z) * own * (1. - 0.5 * ring as f64), z)
    };
    let face = |skin: &mut Skin, p: [DVec3; 3], out: DVec3| {
        let n = (p[1] - p[0]).cross(p[2] - p[0]);
        let p = if n.dot(out) < 0. {
            [p[0], p[2], p[1]]
        } else {
            p
        };
        let n = if n.dot(out) < 0. { -n } else { n }.normalize_or(DVec3::Y);
        // The grain runs up the picture.
        let v = p.map(|p| {
            let u = 0.6 * (p.x + 0.7 * p.z);
            skin.vertex(p.to_array(), n.to_array(), [u, 0.5 * p.y], 0., 0, 0.)
        });
        skin.face(v[0], v[1], v[2]);
    };
    for k in 0..ROUND {
        wood.tone = 0.5 * dice(looks, 90 + k as u32);
        face(
            &mut wood,
            [floor(0, 0), floor(1, k + 1), floor(1, k)],
            DVec3::Y,
        );
        let [a, b, c, d] = [floor(1, k), floor(1, k + 1), floor(2, k), floor(2, k + 1)];
        face(&mut wood, [a, b, c], DVec3::Y);
        face(&mut wood, [b, d, c], DVec3::Y);
    }
    let count = match detail {
        Detail::Near => grain.count,
        Detail::Middle => grain.count / 3,
        Detail::Far | Detail::Distant => 7,
    };
    let wide = grain.wide * (f64::from(grain.count) / f64::from(count)).sqrt();
    for i in 0..count {
        let a = f64::from(i) * 2.399_963;
        let far = 0.46 * ((f64::from(i) + 0.5) / f64::from(count)).sqrt();
        let (x, z) = (far * a.cos(), far * a.sin());
        let (out, along) = (dvec3(a.cos(), 0., a.sin()), dvec3(-a.sin(), 0., a.cos()));
        let own = 1. - grain.ragged * draw.next();
        let high = long(x, z) * own;
        // Flat along the rings, as wood splits.
        let (broad, thin) = (
            wide * (0.6 + 0.9 * draw.next()),
            wide * (0.25 + 0.3 * draw.next()),
        );
        let foot = dvec3(x, -0.12, z);
        // Torn ones stand off a little, most at the edge.
        let bows =
            0.10 * high * (draw.next() - 0.2) * out + 0.08 * high * (draw.next() - 0.5) * along;
        let tip = foot + (high + 0.12) * DVec3::Y + bows;
        let middle = foot.lerp(tip, 0.45 + 0.3 * draw.next()) - 0.25 * bows;
        let tapers = 0.55 + 0.4 * draw.next();
        let ring = |at: DVec3, by: f64| {
            [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]]
                .map(|[u, v]| at + by * (0.5 * broad * u * along + 0.5 * thin * v * out))
        };
        // It ends as a chisel or in a point.
        let ends = if dead { 0.7 } else { 0.35 * draw.next() };
        let rings = [ring(foot, 1.), ring(middle, tapers), ring(tip, ends)];
        wood.tone = 0.25 + 0.75 * draw.next();
        for w in rings.windows(2) {
            for k in 0..4 {
                let n = (k + 1) % 4;
                let away = w[0][k] + w[0][n] - 2. * if w[0] == rings[0] { foot } else { middle };
                face(&mut wood, [w[0][k], w[0][n], w[1][k]], away);
                face(&mut wood, [w[0][n], w[1][n], w[1][k]], away);
            }
        }
        let t = rings[2];
        face(&mut wood, [t[0], t[1], t[2]], DVec3::Y);
        face(&mut wood, [t[0], t[2], t[3]], DVec3::Y);
    }
    // Teeth of bark around the edge, and strips that peel off it.
    let teeth = match detail {
        Detail::Near => 30,
        Detail::Middle => 12,
        Detail::Far | Detail::Distant => 0,
    };
    let round = |a: f64, far: f64, y: f64| dvec3(far * a.cos(), y, far * a.sin());
    let mut sheet = |rows: &[[DVec3; 2]], out: DVec3| {
        for w in rows.windows(2) {
            let first = bark.part.vertices.len() as u32;
            for p in [w[0][0], w[0][1], w[1][0], w[1][1]] {
                let u = p.z.atan2(p.x) * 0.5;
                bark.vertex(p.to_array(), out.to_array(), [u, p.y], 0., 0, 0.);
            }
            // The crowd draws both sides of it.
            bark.face(first, first + 2, first + 1);
            bark.face(first + 1, first + 2, first + 3);
        }
    };
    for k in 0..teeth {
        let per = 2. * PI / f64::from(teeth);
        let a = (f64::from(k) + 0.5) * per;
        let high = long(0.5 * a.cos(), 0.5 * a.sin()) * (0.08 + 0.42 * draw.next().powi(2));
        let lean = 0.01 + 0.05 * draw.next();
        let off = 0.3 * per * (draw.next() - 0.5);
        let rows = [
            [
                round(a - 0.55 * per, 0.503, -0.06),
                round(a + 0.55 * per, 0.503, -0.06),
            ],
            [
                round(a - 0.35 * per + off, 0.505 + 0.4 * lean, 0.55 * high),
                round(a + 0.30 * per + off, 0.505 + 0.4 * lean, 0.6 * high),
            ],
            [
                round(a + off, 0.505 + lean, high),
                round(a + off + 0.05, 0.505 + lean, 0.95 * high),
            ],
        ];
        sheet(&rows, round(a, 1., 0.));
    }
    let strips = if detail == Detail::Near {
        grain.strips
    } else {
        0
    };
    for _ in 0..strips {
        let a = tension + 2.6 * (draw.next() - 0.5);
        let long = grain.peels * (0.45 + 0.55 * draw.next());
        let wide = 0.10 + 0.16 * draw.next();
        let curls = 0.25 + 0.5 * draw.next();
        const PIECES: usize = 6;
        let rows: [_; PIECES + 1] = std::array::from_fn(|k| {
            let t = k as f64 / PIECES as f64;
            // Up, then outwards and over.
            let (up, out) = (
                long * (t - 0.75 * curls * t * t * t),
                curls * long * t * t * 0.55,
            );
            let half = 0.5 * wide * (1. - 0.6 * t * t);
            [-half, half].map(|h| round(a + h / 0.5, 0.505 + out, up - 0.05))
        });
        sheet(&rows, round(a, 1., 0.3).normalize());
    }
    let mut parts = vec![wood.part, bark.part];
    parts.retain(|p| !p.indices.is_empty());
    parts
}
/// The wood of a torn end alone, on a stem that is `diameter` thick there: it looks up Y, its
/// rim at the height of the origin.
pub fn wound(diameter: f64, seed: u32) -> Part {
    let mut wood =
        splinters(&crate::species::SPRUCE, false, true, seed, Detail::Near).swap_remove(0);
    for v in &mut wood.vertices {
        v.position = v.position.map(|v| v * diameter as f32);
    }
    wood
}
/// Fibres 1 long and 1 thick from their middle, which hold a stem together as it folds.
pub fn fibre(looks: u32) -> Part {
    let mut wood = Skin::new(surface::bare(Surface::Wood, "torn"));
    let mut draw = Draw(hash(looks, 0xf1b7));
    const PIECES: usize = 8;
    for _ in 0..4 {
        let from = [draw.next() - 0.5, draw.next() - 0.5].map(|v| 1.2 * v);
        let bows = [draw.next() - 0.5, draw.next() - 0.5];
        let wide = 0.35 + 0.35 * draw.next();
        wood.tone = 0.4 + 0.6 * draw.next();
        let rings: [_; PIECES + 1] = std::array::from_fn(|k| {
            let t = k as f64 / PIECES as f64;
            let bow = 4. * t * (1. - t);
            let at = [from[0] + bows[0] * bow, t, from[1] + bows[1] * bow];
            (at, wide * (0.75 + 0.25 * bow), t, t.min(0.999), 0.)
        });
        wood.rings(&rings, [[1., 0., 0.], [0., 0., 1.]], 3, 0);
    }
    for v in &mut wood.part.vertices {
        v.uv = [0.03 * v.position[0], 0.4 * v.position[1]];
    }
    wood.part
}
/// Something small that flies or lies, 1 long along X and flat along Y, from its middle. `soil`
/// is the colour of a crumb.
pub fn bit(kind: Kind, tree: &Species, soil: [f32; 3], looks: u32) -> Part {
    let mut draw = Draw(hash(looks, 0xb17 + kind as u32));
    let plain = |low, high| Skin::new(surface::Material::plain(Surface::Soil, low, high));
    let flat = |skin: &mut Skin, p: [DVec3; 3]| {
        let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or(DVec3::Y);
        let v = p.map(|p| {
            skin.vertex(
                p.to_array(),
                n.to_array(),
                [0.1 * p.z, 0.1 * p.x],
                0.,
                0,
                0.,
            )
        });
        skin.face(v[0], v[1], v[2]);
    };
    match kind {
        Kind::Crumb => {
            let of = soil.map(|v| 0.75 * v);
            let mut skin = plain(of, soil.map(|v| 1.15 * v));
            let (corners, faces) = super::plate::ball(false);
            let places: Vec<_> = corners
                .iter()
                .enumerate()
                .map(|(i, c)| *c * dvec3(0.5, 0.36, 0.42) * (0.75 + 0.5 * dice(looks, i as u32)))
                .collect();
            for (i, f) in faces.into_iter().enumerate() {
                skin.tone = dice(looks, 50 + i as u32);
                flat(&mut skin, f.map(|i| places[i as usize]));
            }
            skin.part
        }
        Kind::Chip | Kind::Bark => {
            let mut skin = if kind == Kind::Chip {
                Skin::new(surface::bare(Surface::Wood, "torn"))
            } else {
                Skin::new(bark(tree, false, tree.shape == "pine"))
            };
            // A splinter with pointed ends, or a scale of bark.
            let [wide, thick] = if kind == Kind::Chip {
                [0.10 + 0.12 * draw.next(), 0.04 + 0.05 * draw.next()]
            } else {
                [0.45 + 0.3 * draw.next(), 0.06]
            };
            let mut ring = |x: f64, by: f64| {
                let aside = 0.12 * (draw.next() - 0.5);
                [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]].map(|[y, z]: [f64; 2]| {
                    dvec3(
                        x,
                        0.5 * thick * y - 0.1 * x * x,
                        by * 0.5 * wide * z + aside,
                    )
                })
            };
            let ends = if kind == Kind::Chip {
                [0.2, 0.35]
            } else {
                [0.7, 0.6]
            };
            let rings = [
                ring(-0.5, ends[0]),
                ring(-0.1, 1.),
                ring(0.2, 0.9),
                ring(0.5, ends[1]),
            ];
            skin.tone = 0.6;
            for w in rings.windows(2) {
                for k in 0..4 {
                    let n = (k + 1) % 4;
                    flat(&mut skin, [w[0][k], w[1][k], w[0][n]]);
                    flat(&mut skin, [w[0][n], w[1][k], w[1][n]]);
                }
            }
            skin.part
        }
        Kind::Leaf => {
            let [low, high] = match tree.shape {
                "oak" => [[0.045, 0.085, 0.016], [0.11, 0.16, 0.035]],
                "hazel" => [[0.06, 0.11, 0.02], [0.14, 0.2, 0.05]],
                _ => [[0.065, 0.11, 0.02], [0.19, 0.24, 0.05]],
            };
            let mut skin = plain(low, high);
            skin.tone = draw.next();
            // Folded along its middle, with a stalk.
            let half = if tree.shape == "oak" { 0.27 } else { 0.36 };
            let edge = |side: f64| {
                [[-0.3, 0.55], [0., 1.], [0.28, 0.62]]
                    .map(|[x, w]: [f64; 2]| dvec3(x, 0.10 * w, side * half * w))
            };
            let [from, to] = [dvec3(-0.42, 0., 0.), dvec3(0.5, -0.04, 0.)];
            for side in [-1., 1.] {
                let [a, b, c] = edge(side);
                flat(&mut skin, [from, a, b]);
                flat(&mut skin, [from, b, to]);
                flat(&mut skin, [b, c, to]);
            }
            flat(
                &mut skin,
                [from, dvec3(-0.6, 0.03, 0.015), dvec3(-0.6, 0.03, -0.015)],
            );
            skin.part
        }
        Kind::Needles => {
            let mut skin = plain([0.028, 0.05, 0.016], [0.06, 0.09, 0.03]);
            // Spruce: short needles all along a twig. Pine: a tuft of long ones at its tip.
            let (many, from, step, ahead, aside) = if tree.shape == "pine" {
                (16, -0.36, 0.012, 0.62, 0.3)
            } else {
                (32, -0.45, 0.026, 0.09, 0.12)
            };
            for i in 0..many {
                // Each turns on by the golden angle, so that none hides another.
                let (sin, cos) = (2.4 * f64::from(i)).sin_cos();
                let from = dvec3(from + step * f64::from(i), 0., 0.);
                let grown = 0.75 + 0.5 * draw.next();
                let out = grown * dvec3(ahead, 0.8 * aside * sin, aside * cos);
                skin.tone = draw.next();
                let side = 0.007 * dvec3(0., -cos, sin);
                flat(&mut skin, [from - side, from + side, from + out]);
            }
            let to = if tree.shape == "pine" { -0.15 } else { 0.4 };
            for side in [0.012 * DVec3::Z, 0.012 * DVec3::Y] {
                let foot = -0.5 * DVec3::X;
                flat(&mut skin, [foot - side, foot + side, to * DVec3::X]);
            }
            skin.part
        }
        Kind::Twig => {
            let mut skin = plain([0.05, 0.035, 0.024], [0.12, 0.09, 0.065]);
            let mut rod = |from: DVec3, to: DVec3, r: f64| {
                skin.tone = draw.next();
                let mut middle = from.lerp(to, 0.5);
                middle.y += 0.05 * (draw.next() - 0.5);
                skin.winds(
                    &[(from, r), (middle, 0.85 * r), (to, 0.5 * r)],
                    3,
                    &|_| 0.,
                    0,
                );
            };
            rod(dvec3(-0.5, 0., 0.), dvec3(0.5, 0.02, 0.04), 0.014);
            rod(dvec3(-0.1, 0., 0.), dvec3(0.25, 0.05, 0.24), 0.009);
            rod(dvec3(0.1, 0., 0.02), dvec3(0.42, -0.03, -0.16), 0.008);
            skin.part
        }
    }
}
