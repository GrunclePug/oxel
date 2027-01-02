//! Pictures of a planet without a graphics card:
//!
//! ```text
//! pictures globe                        the whole planet and its numbers
//! pictures sites [mountain mouth ...]   the measured windows, 5 levels and 3 steps of fine ground
//! pictures above LAT LON WIDTH          a square from above, WIDTH in metres
//! pictures from LAT LON HEADING [UP]    what a player sees from UP metres above the ground
//! ```
//!
//! They go to `target/captures/world`. Light comes from the north-west. A comma
//! between two of them draws both on one planet, which is quicker.
use glam::{DVec3, dvec2};
use oxel_space::terrain::{fine, globe::*, land::Land, moon, noise, sites, sphere::*, stats};
use oxel_space::{Relief, direction};
use rayon::prelude::*;
use std::f64::consts::{PI, TAU};
use std::path::Path;

const OUT: &str = "target/captures/world";

fn mix(p: &[(f64, [f64; 3])], x: f64) -> [f64; 3] {
    let k = p.iter().position(|q| x < q.0).unwrap_or(p.len());
    match k {
        0 => p[0].1,
        k if k == p.len() => p[k - 1].1,
        k => {
            let t = (x - p[k - 1].0) / (p[k].0 - p[k - 1].0);
            std::array::from_fn(|c| p[k - 1].1[c] + t * (p[k].1[c] - p[k - 1].1[c]))
        }
    }
}
/// Bytes of a picture for linear light.
fn srgb(c: [f32; 3]) -> [f64; 3] {
    c.map(|c| 255. * f64::from(c).powf(1. / 2.2))
}
/// Colour of ground under water, `d` metres deep.
fn sea(d: f64) -> [f64; 3] {
    mix(
        &[
            (0., [158., 205., 215.]),
            (40., [128., 185., 208.]),
            (200., [92., 156., 194.]),
            (2500., [42., 92., 146.]),
            (4500., [26., 60., 112.]),
            (7000., [14., 30., 70.]),
        ],
        d,
    )
}
/// Plain colours of heights for land.
fn land(z: f64) -> [f64; 3] {
    mix(
        &[
            (0., [96., 134., 88.]),
            (250., [140., 158., 104.]),
            (800., [186., 172., 122.]),
            (1800., [168., 142., 116.]),
            (3200., [150., 134., 126.]),
            (4600., [196., 192., 192.]),
            (6500., [240., 240., 242.]),
        ],
        z,
    )
}
fn save(name: &str, width: usize, rgb: Vec<u8>) {
    let file = Path::new(OUT).join(format!("{name}.png"));
    let height = rgb.len() / 3 / width;
    image::save_buffer(
        &file,
        &rgb,
        width as u32,
        height as u32,
        image::ColorType::Rgb8,
    )
    .expect("a picture");
    println!("{}", file.display());
}
/// `z` runs row by row from the top. `exaggerate` steepens the light only.
fn shade(
    name: &str,
    z: &[f32],
    width: usize,
    pitch: f64,
    exaggerate: f64,
    colour: impl Fn(usize, f64) -> [f64; 3],
) {
    let height = z.len() / width;
    let at = |x: usize, y: usize| f64::from(z[y * width + x]);
    let rgb = (0..z.len())
        .flat_map(|k| {
            let (x, y) = (k % width, k / width);
            let (l, r) = (x.saturating_sub(1), (x + 1).min(width - 1));
            let (u, d) = (y.saturating_sub(1), (y + 1).min(height - 1));
            let gx = (at(r, y) - at(l, y)) / ((r - l) as f64 * pitch) * exaggerate;
            let gy = (at(x, u) - at(x, d)) / ((d - u) as f64 * pitch) * exaggerate;
            let light =
                ((gx * 0.5 - gy * 0.5 + 0.5f64.sqrt()) / (1. + gx * gx + gy * gy).sqrt()).max(0.);
            colour(k, at(x, y)).map(|c| (c * (0.25 + 1.05 * light)).clamp(0., 255.) as u8)
        })
        .collect();
    save(name, width, rgb);
}

fn globe(planet: &Land) {
    let g = &*planet.world().globe;
    for (name, v) in stats::globe(g) {
        println!("globe/{name} {v:.4}");
    }
    const WIDTH: usize = 2048;
    let cells: Vec<usize> = (0..WIDTH * WIDTH / 2)
        .into_par_iter()
        .map(|k| {
            let lon = ((k % WIDTH) as f64 + 0.5) / WIDTH as f64 * TAU;
            let lat = (0.5 - ((k / WIDTH) as f64 + 0.5) / (WIDTH / 2) as f64) * PI;
            index(g.sphere.cell(
                [lat.cos() * lon.cos(), lat.cos() * lon.sin(), lat.sin()],
                g.level,
            ))
        })
        .collect();
    let z: Vec<f32> = cells.iter().map(|&k| g.mean(k)).collect();
    let by = TAU * RADIUS / WIDTH as f64;
    shade("globe", &z, WIDTH, by, 12., |k, z| {
        let f = g.flow(cells[k]);
        if f.water > 1.5e10 && z > 0. {
            [40., 80., 170.]
        } else if z < 0. {
            sea(-z)
        } else if f.pool > 0. && (z as f32) < f.pool {
            [70., 120., 190.]
        } else {
            land(z)
        }
    });
    shade("climate", &z, WIDTH, by, 12., |k, _| {
        let p = g.sphere.centre(id_of(g.level, cells[k]));
        srgb(planet.colour(DVec3::from(p)))
    });
}

fn windows(planet: &Land, pick: &[&str]) {
    let w = planet.world();
    for site in sites::sites(w, pick) {
        let up = DVec3::from(site.at);
        let [lat, lon] = oxel_space::degrees(up);
        println!("{} at {lat:.4} {lon:.4}", site.name);
        for (name, v) in sites::rows(w, &site) {
            println!("{name} {v:.4}");
        }
        for v in &site.views {
            let big = 3e3 * pitch(v.level).powi(2);
            shade(
                &format!("{}-{}", site.name, v.level),
                &v.mean,
                sites::WINDOW,
                pitch(v.level),
                1.,
                |k, z| {
                    let f = v.flow[k];
                    if z < f64::from(f.pool) {
                        sea(f64::from(f.pool) - z)
                    } else if f64::from(f.area) > big && f.water > 1e6 {
                        [70., 130., 200.]
                    } else {
                        land(z)
                    }
                },
            );
        }
        for by in [4.8, 1., 0.25] {
            above(planet, &format!("{}-{by}m", site.name), up, by, 1000);
        }
    }
}
/// Fine ground from above, north at the top.
fn above(planet: &Land, name: &str, up: DVec3, by: f64, size: usize) {
    let [east, north] = [
        DVec3::Z.cross(up).normalize(),
        up.cross(DVec3::Z.cross(up).normalize()),
    ];
    planet.prepare(up, 0.72 * by * size as f64);
    let half = 0.5 * (size as f64 - 1.);
    let spots: Vec<fine::Spot> = (0..size * size)
        .into_par_iter()
        .with_min_len(size)
        .map(|k| {
            let [x, y] =
                [(k % size) as f64 - half, half - (k / size) as f64].map(|v| v * by / RADIUS);
            planet.spot((up + east * x + north * y).normalize())
        })
        .collect();
    let top: Vec<f32> = spots
        .iter()
        .map(|s| {
            s.column
                .water_level
                .map_or(s.column.height, |l| l.max(s.column.height)) as f32
        })
        .collect();
    shade(name, &top, size, by, 1., |k, _| srgb(spots[k].colour()));
}

/// What an eye sees, drawn from near to far along each column of the picture.
fn from(planet: &Land, name: &str, eye: DVec3, heading: f64, above: f64) {
    const SIZE: [usize; 2] = [1200, 600];
    const WIDE: f64 = 1.2;
    let east = DVec3::Z.cross(eye).normalize();
    let north = eye.cross(east);
    let ground = |p: DVec3, by: f64| -> (f64, [f64; 3]) {
        // Beyond a few kilometres the mean of the land is enough.
        if by > 4.8 {
            let z = planet.height(p, by);
            let c = srgb(planet.colour(p));
            return (z.max(0.), if z < 0. { sea(-z) } else { c });
        }
        let s = planet.spot(p);
        let z = s.column.height;
        (
            s.column.water_level.map_or(z, |l| l.max(z)),
            srgb(s.colour()),
        )
    };
    let focus = SIZE[0] as f64 / 2. / (WIDE / 2.).tan();
    planet.prepare(eye, 4.8 * focus * 0.7);
    let here = ground(eye, 0.1).0 + above;
    let light = (north * 0.45 - east * 0.55 + eye * 0.7).normalize();
    // Distances grow by two pixels' width at each step.
    let far: Vec<f64> = std::iter::successors(Some(0.8), |d| Some(d * (1. + 2. / focus) + 0.01))
        .take_while(|&d| d < 9e4)
        .collect();
    let across = |x: usize| (x as f64 + 0.5 - SIZE[0] as f64 / 2.) / focus;
    let seen: Vec<Vec<(f64, [f64; 3])>> = (0..SIZE[0])
        .into_par_iter()
        .map(|x| {
            let turn = heading.to_radians() + across(x).atan();
            let way = north * turn.cos() + east * turn.sin();
            far.iter()
                .map(|&d| {
                    ground(
                        eye * (d / RADIUS).cos() + way * (d / RADIUS).sin(),
                        d / focus,
                    )
                })
                .collect()
        })
        .collect();
    let rows: Vec<Vec<[u8; 3]>> = (0..SIZE[0])
        .into_par_iter()
        .map(|x| {
            let turn = heading.to_radians() + across(x).atan();
            let (way, side) = (
                north * turn.cos() + east * turn.sin(),
                east * turn.cos() - north * turn.sin(),
            );
            let next = if x + 1 < SIZE[0] { x + 1 } else { x - 1 };
            let apart = across(next).atan() - across(x).atan();
            let mut out = vec![[0u8; 3]; SIZE[1]];
            let mut top = SIZE[1];
            for (k, &d) in far.iter().enumerate().skip(1) {
                let (z, colour) = seen[x][k];
                // The globe curves away.
                let rise = (z - here - d * d / (2. * RADIUS)) / d * across(x).hypot(1.);
                let upper = (0.42 * SIZE[1] as f64 - rise * focus).max(0.) as usize;
                if upper >= top {
                    continue;
                }
                let slope = dvec2(
                    (z - seen[x][k - 1].0) / (d - far[k - 1]),
                    (seen[next][k].0 - z) / (d * apart),
                );
                let normal = (eye - way * slope.x - side * slope.y).normalize();
                let bright = 0.3 + 0.95 * normal.dot(light).max(0.);
                let haze = 1. - (-d / 4.5e4).exp();
                let c: [u8; 3] = std::array::from_fn(|k| {
                    (colour[k] * bright * (1. - haze) + [178., 200., 224.][k] * haze)
                        .clamp(0., 255.) as u8
                });
                out[upper..top].fill(c);
                top = upper;
                if top == 0 {
                    break;
                }
            }
            for (y, row) in out[..top].iter_mut().enumerate() {
                let t = y as f64 / (0.45 * SIZE[1] as f64);
                *row = std::array::from_fn(|k| {
                    ([104., 150., 204.][k] * (1. - t) + [190., 208., 228.][k] * t).clamp(0., 255.)
                        as u8
                });
            }
            out
        })
        .collect();
    save(
        name,
        SIZE[0],
        (0..SIZE[0] * SIZE[1])
            .flat_map(|k| rows[k % SIZE[0]][k / SIZE[0]])
            .collect(),
    );
}

fn airless(seed: u64, s: &Sphere) {
    let at = DVec3::from(moon::shore(seed, s));
    let [east, north] = [
        DVec3::Z.cross(at).normalize(),
        at.cross(DVec3::Z.cross(at).normalize()),
    ];
    for (name, by) in [("moon-far", 1200.), ("moon-mid", 60.), ("moon-near", 2.)] {
        let v: Vec<(f64, f64)> = (0..1_000_000)
            .into_par_iter()
            .map(|k| {
                let [x, y] = [f64::from(k % 1000) - 500., 500. - f64::from(k / 1000)]
                    .map(|v| v * by / moon::MOON);
                moon::moon(
                    seed,
                    s,
                    (at + east * x + north * y).normalize().to_array(),
                    1.5 * by,
                )
            })
            .collect();
        let z: Vec<f32> = v.iter().map(|v| v.0 as f32).collect();
        shade(name, &z, 1000, by, 1., |k, _| [150. - 62. * v[k].1; 3]);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::fs::create_dir_all(OUT).expect("a folder");
    let planet = Land::open(7).expect("a globe");
    for words in args.split(|a| a == ",") {
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let number = |k: usize| words.get(k).and_then(|w| w.parse::<f64>().ok());
        let place = || {
            direction(
                number(1).expect("a latitude"),
                number(2).expect("a longitude"),
            )
        };
        let tag = || words[1..].join("_");
        match words.first() {
            Some(&"globe") => globe(&planet),
            Some(&"sites") => windows(&planet, &words[1..]),
            Some(&"above") => above(
                &planet,
                &format!("above-{}", tag()),
                place(),
                number(3).expect("a width") / 1200.,
                1200,
            ),
            Some(&"from") => from(
                &planet,
                &format!("from-{}", tag()),
                place(),
                number(3).expect("a heading"),
                number(4).unwrap_or(2.5),
            ),
            Some(&"moon") => airless(noise::hash(7, 1), &planet.world().globe.sphere),
            _ => println!("globe, sites, above, from or moon"),
        }
    }
}
