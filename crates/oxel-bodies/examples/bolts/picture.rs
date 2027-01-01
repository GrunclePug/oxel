//! Draws the benches without a graphics card, to check their shapes:
//! `cargo run --release -p oxel-bodies --example bolts_picture -- <folder>`.
use glam::{DQuat as Q, DVec3 as V, Vec3};
use oxel_bodies::Bodies;
use oxel_bodies::bolts::{Exhibit, Hands, Works, mesh::Shape, scene::Thing, shapes};
use oxel_ground::{Column, Domain, Location, systems::TICK};

const WIDE: usize = 1280;
const HIGH: usize = 800;
/// Samples along each side of a pixel.
const FINE: usize = 2;

struct Picture {
    depth: Vec<f32>,
    colour: Vec<Vec3>,
    eye: V,
    axes: [V; 3],
    zoom: f64,
}
impl Picture {
    fn new(eye: V, to: V, zoom: f64) -> Self {
        let ahead = (to - eye).normalize();
        let right = ahead.cross(V::Y).normalize();
        let count = WIDE * HIGH * FINE * FINE;
        let sky = |i: usize| {
            let down = (i / (WIDE * FINE)) as f32 / (HIGH * FINE) as f32;
            Vec3::new(0.30, 0.36, 0.42).lerp(Vec3::splat(0.55), down)
        };
        Self {
            depth: vec![0.; count],
            colour: (0..count).map(sky).collect(),
            eye,
            axes: [right, right.cross(ahead), ahead],
            zoom,
        }
    }
    fn draw(&mut self, shape: &Shape, at: V, turn: Q) {
        let (w, h) = ((WIDE * FINE) as f64, (HIGH * FINE) as f64);
        let ends: Vec<_> = shape
            .corners
            .iter()
            .map(|c| {
                let world = at + turn * Vec3::from_array(c.at).as_dvec3();
                let own = self.axes.map(|a| a.dot(world - self.eye));
                let k = self.zoom * h / own[2];
                let place = [0.5 * w + own[0] * k, 0.5 * h - own[1] * k, 1. / own[2]];
                let normal = turn * Vec3::from_array(c.normal).as_dvec3();
                (
                    place,
                    shade(c.look, normal, (self.eye - world).normalize()),
                    own[2],
                )
            })
            .collect();
        for t in shape.indices.chunks(3) {
            let [a, b, c] = [0, 1, 2].map(|k| &ends[t[k] as usize]);
            if a.2 < 0.02 || b.2 < 0.02 || c.2 < 0.02 {
                continue;
            }
            let edge = |p: &[f64; 3], q: &[f64; 3], x: f64, y: f64| {
                (q[0] - p[0]) * (y - p[1]) - (q[1] - p[1]) * (x - p[0])
            };
            let area = edge(&a.0, &b.0, c.0[0], c.0[1]);
            // Against the clock on a picture whose Y goes down.
            if area >= -1e-9 {
                continue;
            }
            let span = |k: usize, most: f64| {
                let v = [a.0[k], b.0[k], c.0[k]];
                let low = v.iter().copied().fold(f64::MAX, f64::min).clamp(0., most);
                let high = v.iter().copied().fold(f64::MIN, f64::max).clamp(0., most);
                low as usize..(high.ceil() as usize)
            };
            for y in span(1, h) {
                for x in span(0, w) {
                    let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
                    let s = [
                        edge(&b.0, &c.0, px, py) / area,
                        edge(&c.0, &a.0, px, py) / area,
                        edge(&a.0, &b.0, px, py) / area,
                    ];
                    if s.iter().any(|s| *s < 0.) {
                        continue;
                    }
                    let near = (s[0] * a.0[2] + s[1] * b.0[2] + s[2] * c.0[2]) as f32;
                    let i = y * WIDE * FINE + x;
                    if near > self.depth[i] {
                        self.depth[i] = near;
                        self.colour[i] = a.1 * s[0] as f32 + b.1 * s[1] as f32 + c.1 * s[2] as f32;
                    }
                }
            }
        }
    }
    fn save(&self, path: &std::path::Path) {
        let mut out = image::RgbImage::new(WIDE as u32, HIGH as u32);
        for (x, y, pixel) in out.enumerate_pixels_mut() {
            let mut sum = Vec3::ZERO;
            for k in 0..FINE * FINE {
                let (px, py) = (x as usize * FINE + k % FINE, y as usize * FINE + k / FINE);
                sum += self.colour[py * WIDE * FINE + px];
            }
            let light = sum / (FINE * FINE) as f32;
            let eye = |c: f32| (255. * (c / (1. + 0.35 * c)).clamp(0., 1.).powf(1. / 2.2)) as u8;
            *pixel = image::Rgb([eye(light.x), eye(light.y), eye(light.z)]);
        }
        out.save(path).expect("a picture can be written there");
    }
}
/// A sun, a sky, and for metal a horizon to mirror.
fn shade(look: oxel_bodies::bolts::mesh::Look, normal: V, to_eye: V) -> Vec3 {
    let sun = V::new(0.45, 0.75, 0.5).normalize();
    let colour = Vec3::from_array(look.colour);
    let half = (sun + to_eye).normalize().dot(normal).max(0.);
    let sharp = 2. / f64::from(look.rough).powi(4);
    let gleam = half.powf(sharp) * (sharp + 2.) / 8. * normal.dot(sun).max(0.);
    let back = 2. * normal.dot(to_eye) * normal - to_eye;
    let sky = |v: V| Vec3::splat((0.25 + 0.75 * (0.5 + 0.5 * v.y).powi(2)) as f32);
    let light = Vec3::splat(2.2 * normal.dot(sun).max(0.) as f32) + 0.7 * sky(normal);
    let dull = colour * light * (1. - look.metal);
    let mirror = Vec3::splat(0.04).lerp(colour, look.metal);
    dull + mirror * (sky(back) * 1.1 + Vec3::splat(gleam.min(20.) as f32 * 0.6))
}

fn main() {
    let folder = std::env::args().nth(1).expect("a folder for the pictures");
    let folder = std::path::Path::new(&folder);
    let all = shapes();
    let triangles: usize = all.iter().map(|s| s.indices.len() / 3).sum();
    println!("{} shapes, {triangles} triangles", all.len());
    // Nuts and a bolt by themselves, to look into the thread.
    let mut picture = Picture::new(V::new(0.02, 0.075, 0.085), V::new(0., -0.004, 0.), 1.1);
    for (k, (kind, thing, tilt)) in [
        (Exhibit::Flange, Thing::Nut(0), 0.),
        (Exhibit::Flange, Thing::Nut(2), 0.5),
        (Exhibit::Wheel, Thing::Nut(0), 1.9),
        (Exhibit::Flange, Thing::Bolt, 1.3),
    ]
    .into_iter()
    .enumerate()
    {
        let at = V::new(0.032 * k as f64 - 0.048, 0., 0.);
        let turn = Q::from_rotation_x(tilt);
        picture.draw(&all[thing.shape(kind)], at, turn);
    }
    picture.save(&folder.join("nuts.png"));
    let floor = |_: [f64; 2]| Column::default();
    let mut world = Domain::new_box(floor, [[-3.; 2], [3.; 2]]);
    let bodies = Bodies::join(&mut world);
    for (name, kind, x) in [
        ("wheel", Exhibit::Wheel, -1.),
        ("flange", Exhibit::Flange, 1.),
    ] {
        let mut works = Works::new(&mut world, &bodies, kind, Location::new(x, 0., 0.), 0.);
        let shots = |world: &Domain, works: &Works, what: &str| {
            let (_, turn) = kind.seat();
            let seat = V::new(x, 0., 0.) + kind.seat().0;
            let near = seat + turn * V::new(0.12, 0.42, 0.16);
            let views = [
                ("far", V::new(x + 1.1, 1.35, 2.1), V::new(x, 0.55, 0.)),
                ("near", near, seat),
            ];
            for (view, eye, to) in views {
                let mut picture = Picture::new(eye, to, 1.1);
                let mut ground = Shape::default();
                for i in 0..1024 {
                    let (a, b) = (f64::from(i % 32) - 15.5, f64::from(i / 32) - 15.5);
                    let light = if (i % 32 + i / 32) % 2 == 0 {
                        0.30
                    } else {
                        0.26
                    };
                    let grey =
                        oxel_bodies::bolts::mesh::look([light, light, 0.93 * light], 0.9, 0.);
                    let square = [(0., 0.), (0., 1.), (1., 1.), (1., 0.)];
                    let square = square.map(|(x, z)| V::new(a + x - 0.5, 0., b + z - 0.5) * 0.25);
                    ground.face(&square, grey);
                }
                picture.draw(&ground, V::ZERO, Q::IDENTITY);
                for piece in works.pieces(world) {
                    let at = V::from_array(piece.at.relative_to(Location::ZERO));
                    picture.draw(&all[piece.shape], at, Q::from_array(piece.turn));
                }
                picture.save(&folder.join(format!("{name}-{what}-{view}.png")));
            }
            println!("{name} {what}: {:?}", works.bench(world).gauges());
        };
        let still = Hands {
            there: true,
            ..Hands::default()
        };
        go(&mut world, &mut works, still, 0.5);
        shots(&world, &works, "new");
        let ring = Hands {
            tool: 1,
            turn: 1.,
            hard: true,
            ..still
        };
        go(&mut world, &mut works, ring, 6.);
        shots(&world, &works, "ring");
        go(
            &mut world,
            &mut works,
            Hands {
                tool: 1,
                next: 2,
                turn: 1.,
                ..still
            },
            4.,
        );
        shots(&world, &works, "driver");
        // All of them off again.
        for _ in 0..kind.bolts() {
            go(
                &mut world,
                &mut works,
                Hands {
                    next: 1,
                    turn: -1.,
                    ..still
                },
                4.,
            );
        }
        go(
            &mut world,
            &mut works,
            Hands {
                pull: true,
                ..still
            },
            4.,
        );
        shots(&world, &works, "off");
    }
}
/// The hands do this for a while. What counts for one tick is done at once.
fn go(world: &mut Domain, works: &mut Works, hands: Hands, seconds: f64) {
    let (clock, before) = (
        std::time::Instant::now(),
        works.bench(world).on.all.all.work,
    );
    works.hands(world, hands);
    for _ in 0..(seconds / TICK) as usize {
        world.step_empty(TICK, Location::ZERO);
        let on = Hands {
            next: 0,
            tool: 0,
            put: false,
            ..hands
        };
        works.hands(world, on);
    }
    let took = clock.elapsed().as_secs_f64();
    let now = works.bench(world).on.all.all.work;
    println!(
        "  {took:.2} s for {seconds} s, {} steps, {} rounds, {} without balance",
        now.steps - before.steps,
        now.rounds - before.rounds,
        now.open - before.open
    );
}
