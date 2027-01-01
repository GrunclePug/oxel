//! What is left of a model when one of its rods has broken: the part of the mesh that
//! belongs to that rod, cut off where it broke, with the bare inside of it there. All of it
//! keeps its place in the axes of the file and its texture, so nothing changes its look.
use glam::{DVec3, Vec3, dvec3};
use oxel_bodies::props::{
    Rod,
    frame::Built,
    model::{Corner, Level, Mesh},
    splinter::{ROUND, inside, jag},
};
use std::f64::consts::TAU;

/// A corner of the shader's own colour, without the texture.
const BARE: u8 = 0;
/// Lighter than this is wood, kg/m³. It splinters. What is heavier folds.
const WOOD: f64 = 1000.;
/// How long an edge may be where wood splinters, m, for each detail.
const FINE: [f64; 3] = [0.01, 0.025, 0.06];
/// Rings and slices of the knee in a tube.
const KNEE: [usize; 2] = [8, 16];

/// A corner, and where it is in the axes of the rod.
#[derive(Clone, Copy)]
struct Post {
    at: DVec3,
    look: Corner,
}
impl Post {
    fn between(&self, to: &Self, t: f64) -> Self {
        let s = t as f32;
        let mix = |a: Vec3, b: Vec3| a.lerp(b, s);
        let (a, b) = (&self.look, &to.look);
        let normal = mix(a.normal.into(), b.normal.into()).normalize_or(a.normal.into());
        Self {
            at: self.at.lerp(to.at, t),
            look: Corner {
                position: mix(a.position.into(), b.position.into()).to_array(),
                normal: normal.to_array(),
                uv: [0, 1].map(|k| a.uv[k] + (b.uv[k] - a.uv[k]) * s),
                colour: a.colour,
            },
        }
    }
}
/// Where a rod broke.
struct Break<'a> {
    rod: &'a Rod,
    y: f64,
    /// 1 where what is above it is left, else -1.
    keeps: f64,
}
impl Break<'_> {
    /// How far the edge lies above or below the break there, m. `ring` 0 is the outside of
    /// the rod, 1 is halfway in and 2 the middle.
    fn edge(&self, at: DVec3, ring: usize) -> f64 {
        if self.rod.stuff.density > WOOD {
            return self.y;
        }
        let way = (at.x.atan2(at.z) / TAU).rem_euclid(1.) * ROUND as f64;
        let k = way.floor();
        let [a, b] = [0, 1].map(|n| jag(self.rod, self.y, ring, k as usize + n));
        // Both sides of a break must share the exact same curve regardless of piece length.
        // No rod breaks shorter than 6 * half-width (STUB = 3 diameters), so 2.5 * half-width
        // never reaches the other end.
        let most = 2.5 * self.rod.section.half[0];
        self.y + (a + (b - a) * (way - k)).clamp(-most, most)
    }
    /// How far a corner is on the side that is left, m.
    fn over(&self, post: &Post) -> f64 {
        self.keeps * (post.at.y - self.edge(post.at, 0))
    }
    /// How far from it splinters go, m.
    fn band(&self) -> f64 {
        if self.rod.stuff.density > WOOD {
            0.
        } else {
            5. * self.rod.section.half[0]
        }
    }
    /// Cut a triangle or what is left of one, and note the edge that this makes.
    fn cuts(&self, all: &[Post], rim: &mut Vec<[Post; 2]>) -> Vec<Post> {
        let over: Vec<f64> = all.iter().map(|p| self.over(p)).collect();
        let mut left = vec![];
        let mut edge = vec![];
        for (i, post) in all.iter().enumerate() {
            let k = (i + 1) % all.len();
            if over[i] >= 0. {
                left.push(*post);
            }
            if (over[i] >= 0.) != (over[k] >= 0.) {
                let through = post.between(&all[k], over[i] / (over[i] - over[k]));
                left.push(through);
                edge.push(through);
            }
        }
        if let [a, b] = edge[..] {
            rim.push([a, b]);
        }
        left
    }
}

struct Maker<'a> {
    built: &'a Built,
    member: usize,
    out: Mesh,
    /// Its first corner in this detail.
    first: u32,
}
impl Maker<'_> {
    fn corner(&mut self, look: Corner) {
        self.out
            .indices
            .push(self.out.corners.len() as u32 - self.first);
        self.out.corners.push(look);
    }
    fn fan(&mut self, all: &[Post]) {
        for i in 2..all.len() {
            [0, i - 1, i]
                .into_iter()
                .for_each(|k| self.corner(all[k].look));
        }
    }
    /// A side of the bare inside. `out` is a way that it faces, in the axes of the rod.
    fn bare(&mut self, three: [DVec3; 3], out: DVec3, colour: [u8; 4]) {
        let normal = (three[1] - three[0]).cross(three[2] - three[0]);
        let Some(normal) = normal.try_normalize() else {
            return;
        };
        let turned = normal.dot(out) < 0.;
        let normal = if turned { -normal } else { normal };
        let foot = self.built.off(self.member, DVec3::ZERO);
        let normal = self.built.off(self.member, normal) - foot;
        let order = if turned { [0, 2, 1] } else { [0, 1, 2] };
        for k in order {
            let place = self.built.off(self.member, three[k]);
            self.corner(Corner {
                position: place.as_vec3().to_array(),
                normal: normal.as_vec3().to_array(),
                uv: [0.; 2],
                colour,
            });
        }
    }
    /// Splinters from the rim to the middle.
    fn splinters(&mut self, here: &Break<'_>, rim: &[[Post; 2]]) {
        if rim.is_empty() {
            return;
        }
        let colour = inside(&here.rod.stuff).map(|v| (255. * v).round() as u8);
        let colour = [colour[0], colour[1], colour[2], BARE];
        let count = 2. * rim.len() as f64;
        let middle = rim.iter().flatten().map(|p| p.at).sum::<DVec3>() / count;
        let heart = dvec3(middle.x, here.edge(middle, 2), middle.z);
        let half = |p: DVec3| {
            let at = middle.lerp(p, 0.55);
            dvec3(at.x, here.edge(p, 1), at.z)
        };
        let out = DVec3::Y * -here.keeps;
        for [a, b] in rim.iter().map(|two| two.map(|p| p.at)) {
            let (c, d) = (half(b), half(a));
            self.bare([a, b, c], out, colour);
            self.bare([a, c, d], out, colour);
            self.bare([d, c, heart], out, colour);
        }
    }
    /// A tube closes where it folds. However far it has turned there, a ball between both
    /// ends leaves no gap, and its skin is that of the rim.
    fn knee(&mut self, here: &Break<'_>, rim: &[[Post; 2]]) {
        let Some(first) = rim.first() else { return };
        let round = |p: DVec3| p.x.atan2(p.z);
        let wide = rim.iter().map(|r| r[0].at.x.hypot(r[0].at.z)).sum::<f64>() / rim.len() as f64;
        // That of one end lies in that of the other.
        let radius = wide * if here.keeps < 0. { 0.995 } else { 0.98 };
        let [rings, slices] = KNEE;
        let foot = self.built.off(self.member, DVec3::ZERO);
        let looks: Vec<Corner> = (0..=slices)
            .map(|s| {
                let way = TAU * s as f64 / slices as f64;
                let off = |r: &[Post; 2]| {
                    let far = (round(r[0].at) - way).rem_euclid(TAU);
                    far.min(TAU - far)
                };
                let near = rim.iter().min_by(|a, b| off(a).total_cmp(&off(b)));
                near.unwrap_or(first)[0].look
            })
            .collect();
        let at = |r: usize, s: usize| {
            let (up, high) = (std::f64::consts::PI * r as f64 / rings as f64).sin_cos();
            let (x, z) = (TAU * s as f64 / slices as f64).sin_cos();
            let way = dvec3(up * x, high, up * z);
            let place = self
                .built
                .off(self.member, DVec3::Y * here.y + way * radius);
            Corner {
                position: place.as_vec3().to_array(),
                normal: (self.built.off(self.member, way) - foot)
                    .as_vec3()
                    .to_array(),
                ..looks[s]
            }
        };
        let mut all = vec![];
        for r in 0..rings {
            for s in 0..slices {
                let [a, b, c, d] =
                    [(r, s), (r + 1, s), (r + 1, s + 1), (r, s + 1)].map(|(r, s)| at(r, s));
                all.extend([a, b, c, a, c, d]);
            }
        }
        all.into_iter().for_each(|look| self.corner(look));
    }
}

/// The part of a model that is left of one of its rods. `rod` has the size of a thing that
/// is `scale` times as large as the file.
pub fn part(mesh: &Mesh, built: &Built, member: u8, rod: &Rod, scale: f64) -> Mesh {
    let mut rod = rod.clone();
    rod.span = rod.span.map(|y| y / scale);
    rod.section.half = rod.section.half.map(|v| v / scale);
    let ends = [0, 1].map(|end| {
        rod.torn[end].then_some(Break {
            rod: &rod,
            y: rod.span[end],
            keeps: [1., -1.][end],
        })
    });
    let has = |y: f64| {
        let [low, high] = rod.span;
        (!rod.torn[0] || y >= low) && (!rod.torn[1] || y < high)
    };
    let own = usize::from(member);
    let mut maker = Maker {
        built,
        member: own,
        out: Mesh {
            corners: vec![],
            indices: vec![],
            levels: vec![],
            ball: mesh.ball,
        },
        first: 0,
    };
    for (n, level) in mesh.levels.iter().enumerate() {
        maker.first = maker.out.corners.len() as u32;
        let from = maker.out.indices.len() as u32;
        let mut rims = [vec![], vec![]];
        let indices = level.indices.start as usize..level.indices.end as usize;
        for three in mesh.indices[indices].as_chunks::<3>().0 {
            let first = level.corners.start as usize + three[0] as usize;
            let owner = built.owners[first];
            if owner.member != member || owner.whole.is_some_and(|y| !has(y)) {
                continue;
            }
            let posts = [0, 1, 2].map(|k| {
                let look = mesh.corners[level.corners.start as usize + three[k] as usize];
                let at = built.on(own, Vec3::from(look.position).as_dvec3());
                Post { at, look }
            });
            if owner.whole.is_some() {
                maker.fan(&posts);
                continue;
            }
            for posts in split(posts, &ends, FINE[n.min(2)]) {
                let mut left = posts.to_vec();
                for (end, rim) in ends.iter().zip(&mut rims) {
                    if let Some(end) = end {
                        left = end.cuts(&left, rim);
                    }
                }
                maker.fan(&left);
            }
        }
        for (end, rim) in ends.iter().zip(&rims) {
            match end {
                Some(end) if rod.stuff.density < WOOD => maker.splinters(end, rim),
                Some(end) if rod.section.round => maker.knee(end, rim),
                _ => {}
            }
        }
        if maker.out.indices.len() as u32 == from {
            // The card wants something of every detail.
            let look = mesh.corners[level.corners.start as usize];
            (0..3).for_each(|_| maker.corner(look));
        }
        let (corners, indices) = (maker.out.corners.len(), maker.out.indices.len());
        maker.out.levels.push(Level {
            corners: maker.first..corners as u32,
            indices: from..indices as u32,
        });
    }
    maker.out
}
/// Small triangles where splinters go through a large one. An edge is halved whatever
/// triangle asks, so that two neighbours still fit.
fn split(posts: [Post; 3], ends: &[Option<Break<'_>>; 2], fine: f64) -> Vec<[Post; 3]> {
    let near = |a: &Post, b: &Post| {
        ends.iter().flatten().any(|end| {
            let band = end.band();
            let (low, high) = (a.at.y.min(b.at.y), a.at.y.max(b.at.y));
            band > 0. && low < end.y + band && high > end.y - band
        })
    };
    let (mut open, mut done) = (vec![posts], vec![]);
    while let Some(all) = open.pop() {
        let edges = [0, 1, 2].map(|k| {
            let (a, b) = (&all[k], &all[(k + 1) % 3]);
            let long = a.at.distance(b.at);
            if long > fine && near(a, b) { long } else { 0. }
        });
        let k = (0..3).fold(0, |best, k| if edges[k] > edges[best] { k } else { best });
        if edges[k] == 0. {
            done.push(all);
            continue;
        }
        let [a, b, c] = [0, 1, 2].map(|n| all[(k + n) % 3]);
        let half = a.between(&b, 0.5);
        open.extend([[a, half, c], [half, b, c]]);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_bodies::props::{Kind, Section, Stuff, kinds, model};

    fn area(mesh: &Mesh, level: &Level) -> f64 {
        let at = |i: u32| {
            let corner = mesh.corners[(level.corners.start + i) as usize];
            Vec3::from(corner.position).as_dvec3()
        };
        let own = level.indices.start as usize..level.indices.end as usize;
        (mesh.indices[own].as_chunks::<3>().0.iter())
            .filter(|t| mesh.corners[(level.corners.start + t[0]) as usize].colour[3] != BARE)
            .map(|t| 0.5 * (at(t[1]) - at(t[0])).cross(at(t[2]) - at(t[0])).length())
            .sum()
    }
    fn all_of(kind: &Kind, tears: &[(usize, f64)]) -> (Mesh, Vec<Mesh>) {
        let mesh = model::mesh(kind.glb).unwrap();
        let built = kind.built().unwrap();
        let mut parts = vec![];
        for (k, member) in built.frame.members.iter().enumerate() {
            let whole = Rod {
                span: built.spans[k],
                ..Rod::new(member.stuff, member.section, 1.)
            };
            let cut = tears.iter().find(|t| t.0 == k).map(|t| t.1);
            let spans = cut.map_or(vec![(whole.span, [false; 2])], |y| {
                let [low, high] = whole.span;
                vec![([low, y], [false, true]), ([y, high], [true, false])]
            });
            for (span, torn) in spans {
                let rod = Rod {
                    span,
                    torn,
                    ..whole.clone()
                };
                parts.push(part(&mesh, built, k as u8, &rod, 1.));
            }
        }
        (mesh, parts)
    }
    /// All parts together are the whole, in every detail: nothing is lost, and nothing is
    /// there twice.
    #[test]
    fn the_parts_of_a_thing_are_all_of_it() {
        for kind in kinds::all().filter(|k| k.is_framed()) {
            for tears in [vec![], vec![(0, 0.9)], vec![(0, 0.7), (5, 1.6)]] {
                let (whole, parts) = all_of(kind, &tears);
                for (n, level) in whole.levels.iter().enumerate() {
                    let was = area(&whole, level);
                    let now: f64 = parts.iter().map(|p| area(p, &p.levels[n])).sum();
                    // Knees are new.
                    let knees = if kind.name == "fence" || kind.name == "mooring_post" {
                        0.
                    } else {
                        0.03
                    };
                    let more = now - was;
                    assert!(
                        (-1e-3 * was..1e-3 * was + knees).contains(&more),
                        "{} {tears:?}: {now} m² of {was}",
                        kind.name
                    );
                }
            }
        }
    }
    #[test]
    fn a_frame_fits_its_model() {
        for kind in kinds::all().filter(|k| k.is_framed()) {
            let built = kind.built().unwrap();
            for (member, span) in built.frame.members.iter().zip(&built.spans) {
                let long = member.ends[0].distance(member.ends[1]);
                assert!(
                    span[0].abs() < 0.05 && (span[1] - long).abs() < 0.2,
                    "{}: {span:?} and not {long} m",
                    kind.name
                );
            }
        }
    }
    /// Both sides of a break in wood have the same edge.
    #[test]
    fn splinters_fit() {
        let whole = Rod::new(Stuff::WOOD, Section::round(0.03), 2.);
        let (low, high) = (
            Rod {
                span: [0., 0.8],
                ..whole.clone()
            },
            Rod {
                span: [0.8, 2.],
                ..whole
            },
        );
        for k in 0..50 {
            let way = 0.13 * f64::from(k);
            let at = dvec3(way.sin(), 0., way.cos());
            for ring in 0..3 {
                let [a, b] = [(&low, -1.), (&high, 1.)]
                    .map(|(rod, keeps)| Break { rod, y: 0.8, keeps }.edge(at, ring));
                assert_eq!(a, b);
            }
        }
    }
}
