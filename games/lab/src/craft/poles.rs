//! Poles and posts of a map. `oxel-bodies` lets them stand, bend, break and fly. Here
//! they get their places, and their looks: a painted rod, and splinters where it broke.
use super::Shape;
use glam::{DVec3, dvec3};
use oxel_bodies::{Bodies, Rod, Section, Stuff};
use oxel_ground::{Domain, Location};
use oxel_ground_render::{Gpu, Part, SolidVertex, Solids};
use std::{collections::HashMap, f64::consts::TAU, sync::Arc};

/// Something slender that stands on a map from the start.
#[derive(Clone, Copy, Debug)]
pub struct Pole {
    /// Where it comes out of the ground.
    pub at: Location,
    /// Linear.
    pub colour: [f32; 3],
}
/// How far it stands in the soil and out of it, and half its thickness, m: a round marker
/// of pine as they stand beside pistes and fields.
const DEEP: f64 = 0.5;
const HIGH: f64 = 1.6;
const THICK: f64 = 0.022;
/// A band that shows in the dark and in fog, m over the ground.
const BAND: [f64; 2] = [1.23, 1.47];

/// The poles of a world, on its thread.
#[derive(Default)]
pub struct Poles {
    /// As frames see them, until one of them moves.
    seen: Arc<[Seen]>,
    moves: Option<u64>,
}
/// One of them, or a part of one.
#[derive(Clone, Debug)]
pub struct Seen {
    key: u64,
    rod: Arc<Rod>,
    at: Location,
    turn: [f64; 4],
}
impl Poles {
    pub fn plant(world: &mut Domain, bodies: &Bodies, poles: &[Pole]) -> Self {
        for (i, pole) in poles.iter().enumerate() {
            // Snow holds nothing, so it goes through to the soil.
            let deep = DEEP + world.sample(pole.at).snow;
            let mark = pole
                .colour
                .map(|c| (c.clamp(0., 1.).sqrt() * 255.).round() as u8);
            let rod = Rod {
                span: [-deep, HIGH],
                ..Rod::new(Stuff::WOOD, Section::round(THICK), 1.)
            }
            .marked(u32::from_be_bytes([0, mark[0], mark[1], mark[2]]))
            .seeded(i as u32);
            // None of them stands quite upright.
            let lean = |k: f64| 0.018 * (i as f64 * k).sin();
            let turn = glam::DQuat::from_scaled_axis(dvec3(lean(2.4), 0., lean(4.1)));
            bodies.plant(world, rod, pole.at, deep, turn.to_array());
        }
        Self::default()
    }
    /// What frames see. As long as all of them rest it is the same list.
    pub fn see(&mut self, world: &Domain, bodies: Option<&Bodies>) -> Arc<[Seen]> {
        let moves = bodies.map(|b| b.stirs(world));
        if self.moves != moves {
            self.moves = moves;
            self.seen = (bodies.iter())
                .flat_map(|b| b.rods(world).map(move |(slot, rod)| (b, slot, rod)))
                .filter_map(|(bodies, slot, rod)| {
                    let pose = bodies.pose(world, slot)?;
                    Some(Seen {
                        key: 1 << 62 | u64::from(slot.index()),
                        rod,
                        at: pose.at,
                        turn: pose.turn,
                    })
                })
                .collect();
        }
        self.seen.clone()
    }
}

/// Their shapes on the graphics card. All that look alike share one.
#[derive(Default)]
pub struct Drawn {
    shapes: HashMap<[u64; 7], usize>,
    free: Vec<usize>,
}
impl Drawn {
    /// Another map has others.
    pub fn clear(&mut self) {
        self.free.extend(self.shapes.drain().map(|s| s.1));
    }
    pub fn parts(&mut self, gpu: &Gpu, solids: &mut Solids, seen: &[Seen]) -> Vec<Part> {
        let mut parts = Vec::with_capacity(seen.len());
        for one in seen {
            let shape = *self.shapes.entry(looks(&one.rod)).or_insert_with(|| {
                let shape = shape(&one.rod);
                if let Some(old) = self.free.pop() {
                    solids.reshape(gpu, old, &shape.corners, &shape.indices);
                    return old;
                }
                solids.shape(gpu, &shape.corners, &shape.indices)
            });
            parts.push(Part {
                key: one.key,
                shape,
                at: one.at,
                turn: one.turn,
            });
        }
        parts
    }
}
/// Two rods with the same look alike.
fn looks(rod: &Rod) -> [u64; 7] {
    let torn = rod.torn[0] || rod.torn[1];
    let seed = if torn { u64::from(rod.seed) + 1 } else { 0 };
    [
        rod.span[0].to_bits(),
        rod.span[1].to_bits(),
        rod.section.half[0].to_bits(),
        rod.section.half[1].to_bits() ^ u64::from(rod.section.round),
        rod.stuff.density.to_bits(),
        u64::from(rod.mark) << 2 | u64::from(rod.torn[0]) << 1 | u64::from(rod.torn[1]),
        seed,
    ]
}

/// Sides of a round one, or four for each side of a square one.
const ROUND: usize = 24;
const WHITE: [f32; 3] = [0.9, 0.9, 0.86];

fn shape(rod: &Rod) -> Shape {
    let mut all = Shape::default();
    let paint = rod.mark.to_be_bytes();
    let paint = [1, 2, 3].map(|k| (f32::from(paint[k]) / 255.).powi(2));
    let [low, high] = rod.span;
    // Bands end where the rod does.
    let mut ends = vec![low];
    ends.extend(
        BAND.into_iter()
            .filter(|y| (low + 0.01..high - 0.01).contains(y)),
    );
    ends.push(high);
    let last = ends.len() - 2;
    // Splinters end before the next band, or before those of the other end.
    let room = if last == 0 && rod.torn == [true; 2] {
        0.5 * (high - low)
    } else {
        (ends[1] - low).min(high - ends[last])
    };
    let jag = |y: f64, ring: usize, k: usize| {
        let more = jag(rod, y, ring, k);
        let inward = if y == low { more } else { -more };
        if inward > 0.9 * room {
            more.signum() * 0.9 * room
        } else {
            more
        }
    };
    let edge = |y: f64, torn: bool, k: usize| {
        let more = if torn { jag(y, 0, k) } else { 0. };
        let out = outline(rod, k as f64 / ROUND as f64);
        out + DVec3::Y * (y + more)
    };
    for (i, pair) in ends.windows(2).enumerate() {
        let [from, to] = [pair[0], pair[1]];
        let middle = 0.5 * (from + to);
        let band = (BAND[0]..BAND[1]).contains(&middle);
        let colour = if band { WHITE } else { paint };
        for k in 0..ROUND {
            let corners = [(0, k), (0, k + 1), (1, k + 1), (1, k)].map(|(end, k)| {
                let (y, torn) = if end == 0 {
                    (from, i == 0 && rod.torn[0])
                } else {
                    (to, i == last && rod.torn[1])
                };
                (edge(y, torn, k), normal(rod, k as f64 / ROUND as f64))
            });
            quad(&mut all, corners, colour, if band { 0.3 } else { 0.5 });
        }
    }
    for (end, up) in [(0, -1.), (1, 1.)] {
        let (y, torn) = (rod.span[end], rod.torn[end]);
        let colour = if torn { inside(&rod.stuff) } else { paint };
        // From the rim over a ring to the middle.
        let at = |ring: usize, k: usize| {
            let k = if ring == 2 { 0 } else { k };
            let out = outline(rod, k as f64 / ROUND as f64) * [1., 0.55, 0.][ring];
            let more = if torn { jag(y, ring, k) } else { 0. };
            out + DVec3::Y * (y + more)
        };
        for ring in 0..2 {
            for k in 0..ROUND {
                let all_four = [
                    at(ring, k),
                    at(ring, k + 1),
                    at(ring + 1, k + 1),
                    at(ring + 1, k),
                ];
                flat(&mut all, all_four, up, colour);
            }
        }
    }
    all
}
/// Bare material where it broke.
fn inside(stuff: &Stuff) -> [f32; 3] {
    if stuff.density < 1000. {
        [0.62, 0.42, 0.22]
    } else if stuff.density < 3000. {
        [0.38, 0.37, 0.35]
    } else {
        [0.3, 0.3, 0.3]
    }
}
fn outline(rod: &Rod, share: f64) -> DVec3 {
    let (sin, cos) = (TAU * share).sin_cos();
    let [a, b] = rod.section.half;
    if rod.section.round {
        return dvec3(a * sin, 0., a * cos);
    }
    let far = sin.abs().max(cos.abs());
    dvec3(a * sin / far, 0., b * cos / far)
}
fn normal(rod: &Rod, share: f64) -> DVec3 {
    let (sin, cos) = (TAU * share).sin_cos();
    if rod.section.round {
        return dvec3(sin, 0., cos);
    }
    if sin.abs() > cos.abs() {
        DVec3::X * sin.signum()
    } else {
        DVec3::Z * cos.signum()
    }
}
/// How far the break at `y` lies above or below it at one place, m. Both parts get the same,
/// so they would fit together again. Wood tears along its fibres.
fn jag(rod: &Rod, y: f64, ring: usize, k: usize) -> f64 {
    let noise = |k: usize, salt: u64| {
        let mut h = y.to_bits() ^ u64::from(rod.seed) ^ (k as u64) << 40 ^ salt << 50;
        for _ in 0..3 {
            h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        }
        (h >> 11) as f64 / (1_u64 << 52) as f64 - 1.
    };
    let thick = rod.section.half[0];
    let k = k % ROUND;
    let fine = noise(k, 1 + ring as u64);
    if rod.stuff.density < 1000. {
        // A long tongue on one side, and single splinters.
        let way = TAU * (k as f64 / ROUND as f64 + 0.5 * noise(0, 9));
        let splinter = fine.powi(3).abs() * fine.signum();
        thick * (1.1 * way.cos() * [1., 0.55, 0.][ring] + 3.4 * splinter)
    } else if rod.stuff.density < 3000. {
        0.35 * thick * fine
    } else {
        0.
    }
}
fn corner(at: DVec3, normal: DVec3, colour: [f32; 3], rough: f32) -> SolidVertex {
    SolidVertex {
        position: at.as_vec3().to_array(),
        normal: normal.as_vec3().to_array(),
        colour,
        rough,
        ..Default::default()
    }
}
fn quad(all: &mut Shape, corners: [(DVec3, DVec3); 4], colour: [f32; 3], rough: f32) {
    let first = all.corners.len() as u32;
    let own = corners.map(|(at, normal)| corner(at, normal, colour, rough));
    all.corners.extend(own);
    all.indices.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
}
/// Two triangles, each with the light of its own side.
fn flat(all: &mut Shape, [a, b, c, d]: [DVec3; 4], up: f64, colour: [f32; 3]) {
    for three in [[a, b, c], [a, c, d]] {
        let out = (three[1] - three[0]).cross(three[2] - three[0]);
        if out.length_squared() < 1e-18 {
            continue;
        }
        let out = out.normalize();
        let out = if out.y * up < 0. { -out } else { out };
        let first = all.corners.len() as u32;
        all.corners
            .extend(three.map(|p| corner(p, out, colour, 0.9)));
        let order = if up > 0. { [0, 1, 2] } else { [0, 2, 1] };
        all.indices.extend(order.map(|i| first + i));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    /// Every pole of every map stands where the map says, sleeps, and comes to frames once.
    #[test]
    fn poles_stand_on_their_maps() {
        for map in crate::maps::MAPS.iter() {
            let poles = (map.poles)();
            if poles.is_empty() {
                continue;
            }
            let mut field = crate::field::Field::new(map, &map.sites[0], 42, None);
            let bodies = field.bodies().expect("a map has bodies");
            let seen = &field.report.poles;
            assert_eq!(seen.len(), poles.len(), "{}", map.key);
            for (one, pole) in seen.iter().zip(&poles) {
                let off = one.at.relative_to(pole.at);
                assert!(
                    off[0].hypot(off[2]) < 0.05 && off[1].abs() < 0.15,
                    "{} {off:?}",
                    map.key
                );
            }
            let rods: Vec<_> = bodies.rods(&field.world).collect();
            assert!(rods.iter().all(|r| bodies.stands(&field.world, r.0)));
            let start = field.world.pose().position;
            // All of them sleep from the start, or the first seconds would stutter.
            for tick in 0..90 {
                field
                    .world
                    .step_among(1. / 60., Default::default(), Some(start), &mut []);
                let bodies = field.bodies().expect("a map has bodies");
                let awake = (rods.iter())
                    .filter(|r| !bodies.rests(&field.world, r.0))
                    .count();
                assert!(awake <= 3, "{}: {awake} awake in tick {tick}", map.key);
            }
            let bodies = field.bodies().expect("a map has bodies");
            for (slot, _) in rods {
                assert!(bodies.stands(&field.world, slot) && bodies.rests(&field.world, slot));
            }
            let mut poles = Poles::default();
            let once = poles.see(&field.world, Some(bodies));
            field
                .world
                .step_among(1. / 60., Default::default(), Some(start), &mut []);
            assert!(Arc::ptr_eq(&once, &poles.see(&field.world, field.bodies())));
        }
    }
    /// The two sides of a break are the same surface.
    #[test]
    fn both_parts_of_a_break_fit() {
        let whole = Rod::new(Stuff::WOOD, Section::round(THICK), 2.);
        let part = |span, torn| Rod {
            span,
            torn,
            ..whole.clone()
        };
        let [low, high] = [
            part([0., 0.7], [false, true]),
            part([0.7, 2.], [true, false]),
        ];
        for ring in 0..3 {
            for k in 0..ROUND {
                assert_eq!(jag(&low, 0.7, ring, k), jag(&high, 0.7, ring, k));
            }
        }
        // One close to the white band, and a short one.
        let near = part([0., 1.25], [false, true]);
        let short = part([0.7, 0.84], [true; 2]);
        for rod in [&whole, &low, &high, &near, &short] {
            let shape = shape(rod);
            let at = |i: u32| {
                let corner = &shape.corners[i as usize];
                (
                    Vec3::from(corner.position),
                    Vec3::from(corner.normal),
                    corner.rough,
                )
            };
            for three in shape.indices.chunks(3) {
                let [a, b, c] = [0, 1, 2].map(|i| at(three[i]));
                let out = (b.0 - a.0).cross(c.0 - a.0);
                // All of its side faces outwards.
                assert!(a.2 == 0.9 || out.dot(a.1) > 0., "{:?}: {a:?}", rod.span);
            }
            assert!(
                shape
                    .indices
                    .iter()
                    .all(|i| (*i as usize) < shape.corners.len())
            );
            assert!(
                shape
                    .corners
                    .iter()
                    .all(|c| c.position.iter().all(|v| v.is_finite()))
            );
        }
    }
}
