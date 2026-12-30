//! CPU comparison on the same pinned hits. Left is the first material,
//! right is the mean over the part of that face seen by the pixel.
use super::super::{noise::bumps, shore};
use glam::Vec3;
use image::{Rgb, RgbImage};
use oxel_chunks::{Address, ColumnSample, RayBrick, RayHit, RayScene, Side, Version, Voxel};
use oxel_ground::Column;
use oxel_ground_render::{
    MINERALS,
    crowd::{Picture, SurfaceMean},
    sides,
};
use oxel_plants::shape::pictures::BARK;
use std::collections::HashMap;

// World axes in local face coordinates. Positive faces see high cells first.
fn face(side: Side) -> (usize, bool) {
    match side {
        Side::East => (0, true),
        Side::West => (0, false),
        Side::North => (1, true),
        Side::South => (1, false),
        Side::Up => (2, true),
        Side::Down => (2, false),
    }
}

fn filtered(
    hit: &RayHit,
    raw: SurfaceMean,
    ray: [f32; 3],
    cone: f32,
    pitch: f32,
    mut read: impl FnMut(Address, Version, Side, [u32; 3], u32) -> Option<SurfaceMean>,
) -> SurfaceMean {
    let Some(side) = hit.side else { return raw };
    let width = hit.distance * cone / pitch;
    sides::sample(raw, hit.cell, face(side).0, ray, width, |corner, edge| {
        read(hit.address, hit.version, side, corner, edge)
    })
}

fn plain(colour: [f32; 3], rough: f32) -> SurfaceMean {
    sides::material(
        SurfaceMean {
            colour,
            coverage: 1.,
            ..Default::default()
        },
        rough,
        1.,
    )
}

#[test]
fn rays_see_the_nearest_wall_on_each_side() {
    let address = Address::flat(8, [-2, 3, 0]);
    let coats = [
        SurfaceMean::default(),
        plain(MINERALS[0], 0.4),
        plain(MINERALS[1], 0.8),
    ];
    for axis in 0..3 {
        let wall = |at: [u32; 3]| match at[axis] {
            2 => 1,
            13 => 2,
            _ => 0,
        };
        let mut scene = RayScene::new(address, 0.5, 73);
        scene.insert(
            address,
            RayBrick::volume(|at| Voxel {
                material: wall(at),
                density: 0,
            }),
        );
        let view = scene.snapshot();
        for positive in [false, true] {
            let mut eye = [4.; 3];
            eye[axis] = if positive { 100. } else { -100. };
            let mut dir = [0.; 3];
            dir[axis] = if positive { -1. } else { 1. };
            let hit = view.ray(eye, dir, 0.1, 200.).hit.expect("wall");
            let raw = coats[hit.material as usize];
            let mut reads = 0;
            let visible = filtered(&hit, raw, dir, 0.1, 0.5, |a, version, side, at, edge| {
                assert_eq!((a, version, at, edge), (address, 73, [0; 3], 16));
                assert_eq!(face(side), (axis, positive));
                reads += 1;
                Some(project(side, at, edge, |p| coats[wall(p) as usize]))
            });
            assert_eq!(reads, 1);
            assert_eq!(visible.colour, raw.colour);
            assert_eq!(sides::roughness(visible), sides::roughness(raw));
        }
    }
}

// Compact probe palette. Resolve the game's soil picture once, like its bark
// upload, and use the natural style's linear mineral and turf colours.
fn palette() -> anyhow::Result<[SurfaceMean; 12]> {
    let soil = BARK.iter().find(|p| p.name == "soil").expect("root soil");
    let page = Picture {
        colour: image::load_from_memory(soil.colour)?.into_rgb8(),
        relief: image::load_from_memory(soil.relief)?.into_rgb8(),
    };
    let mut loam = SurfaceMean::default();
    page.averages(false, |_, side, texels| {
        if side == 1 {
            loam = sides::material(texels[0], 0.95, 1.2);
        }
    })?;
    Ok([
        SurfaceMean::default(),
        plain(MINERALS[0], 0.78),
        plain(MINERALS[1], 0.94),
        loam,
        plain(MINERALS[3], 0.56),
        plain([0.060, 0.088, 0.027], 0.92),
        plain([0.215, 0.165, 0.085], 0.92),
        plain([0.050, 0.066, 0.018], 0.92),
        plain([0.095, 0.060, 0.034], 0.92),
        plain([0.030, 0.031, 0.034], 0.92),
        plain([0.33, 0.28, 0.24], 0.83),
        plain([0.018, 0.080, 0.113], 0.16),
    ])
}

// One realisation of the generator's fractional cover on the fine grid.
// The two renders see exactly the same material IDs, including at the shore.
fn grain(land: &Column, mut fraction: f64) -> u8 {
    if land.water_level.is_some_and(|w| w > land.height) {
        return 11;
    }
    if land.asphalt >= 1. || land.asphalt > fraction {
        return 9;
    }
    fraction = (fraction - land.asphalt) / (1. - land.asphalt);
    for (i, v) in land.turf.into_iter().enumerate() {
        fraction -= v;
        if fraction < 0. {
            return 5 + i as u8;
        }
    }
    fraction *= land.soil.iter().sum::<f64>() / (1. - land.turf.iter().sum::<f64>()).max(1e-8);
    for (i, v) in land.soil.into_iter().enumerate() {
        fraction -= v;
        if fraction < 0. {
            return 1 + i as u8;
        }
    }
    10
}

const PITCH: f32 = 0.375;
const WIDTH: u32 = 512;
const HEIGHT: u32 = 320;
const CONE: f32 = 0.20 / WIDTH as f32;

// A probe-only source of side averages until the chunks index supplies them.
// Keep the same column IDs that went into the ray bricks. One terrain query
// per 1.5 m patch, with its material shares sampled at the finer pitch.
struct Tile {
    top: [f32; 16],
    ids: [u8; 256],
}

impl Tile {
    fn generate(x: i128, y: i128) -> Self {
        let site = |i, j| [(16 * x + i) as f64, (16 * y + j) as f64];
        let land: [Column; 16] = std::array::from_fn(|i| {
            let p = site(4 * (i % 4) as i128 + 2, 4 * (i / 4) as i128 + 2);
            shore::grown(p.map(|c| c * f64::from(PITCH)))
        });
        let top = land.map(|c| c.height.max(c.water_level.unwrap_or(c.height)) as f32 / PITCH);
        let ids = std::array::from_fn(|i| {
            let p = site((i % 16) as i128, (i / 16) as i128);
            grain(&land[i / 64 * 4 + i % 16 / 4], 0.5 + 0.5 * bumps(p, 1., 23))
        });
        Self { top, ids }
    }

    fn column(&self, x: u32, y: u32, z: i128) -> ColumnSample {
        ColumnSample {
            material: self.ids[(y * 16 + x) as usize],
            height: self.top[(y / 4 * 4 + x / 4) as usize] - (16 * z) as f32,
            water: 0.,
        }
    }
}

// Test stand-in for one entry of the side index. Project in depth order
// before averaging neighbours, so a gap never leaks the back of a wall.
fn project(
    side: Side,
    corner: [u32; 3],
    edge: u32,
    sample: impl Fn([u32; 3]) -> SurfaceMean,
) -> SurfaceMean {
    let (axis, high) = face(side);
    let mut pixels = [SurfaceMean::default(); 256];
    for v in 0..edge {
        for u in 0..edge {
            let mut p = corner;
            p[(axis + 1) % 3] += u;
            p[(axis + 2) % 3] += v;
            let pixel = &mut pixels[(v * edge + u) as usize];
            for k in 0..edge {
                p[axis] = corner[axis] + if high { edge - 1 - k } else { k };
                let next = sample(p);
                if next.coverage > 0. {
                    *pixel = pixel.over(next);
                    if pixel.coverage == 1. {
                        break;
                    }
                }
            }
        }
    }
    let mut n = edge as usize;
    while n > 1 {
        for i in 0..n * n / 4 {
            let j = 2 * (i / (n / 2) * n + i % (n / 2));
            pixels[i] = SurfaceMean::quarters([j, j + 1, j + n, j + n + 1].map(|k| pixels[k]));
        }
        n /= 2;
    }
    pixels[0]
}

// The same resolved terrain normal on both sides of the comparison.
// Heights and horizontal distances are both in fine cells.
fn terrain_normal(tiles: &HashMap<(i128, i128), Tile>, hit: &RayHit, side: Side) -> Vec3 {
    let (axis, high) = face(side);
    if side == Side::Up {
        let [i, j, _] = hit.address.ijh();
        let x = i * 4 + i128::from(hit.cell[0] / 4);
        let y = j * 4 + i128::from(hit.cell[1] / 4);
        let height = |x: i128, y: i128| {
            let tile = &tiles[&(x.div_euclid(4), y.div_euclid(4))];
            tile.top[(4 * y.rem_euclid(4) + x.rem_euclid(4)) as usize]
        };
        return Vec3::new(
            height(x - 1, y) - height(x + 1, y),
            height(x, y - 1) - height(x, y + 1),
            8.,
        )
        .normalize();
    }
    let mut normal = Vec3::ZERO;
    normal[axis] = if high { 1. } else { -1. };
    normal
}

// Common diffuse sky and directional light. Show the roughness in the
// highlight. All arithmetic up to the final display transfer is linear.
fn shade(s: SurfaceMean, mut normal: Vec3, side: Side, ray: [f32; 3]) -> Rgb<u8> {
    let axis = face(side).0;
    normal[(axis + 1) % 3] += s.slope[0];
    normal[(axis + 2) % 3] += s.slope[1];
    let n = normal.normalize();
    let sun = Vec3::new(-0.43, 0.24, 0.87).normalize();
    let h = (sun - Vec3::from(ray).normalize()).normalize();
    let diffuse = (0.34 + 0.86 * n.dot(sun).max(0.)) * (1. - s.shadow);
    let a2 = sides::roughness(s).powi(4).max(0.0001);
    let spec = 0.01 * a2 / (1. + (a2 - 1.) * n.dot(h).max(0.).powi(2)).powi(2);
    Rgb(s.colour.map(|c| {
        let v = (diffuse * c + spec).clamp(0., 1.);
        let srgb = if v <= 0.0031308 {
            12.92 * v
        } else {
            1.055 * v.powf(1. / 2.4) - 0.055
        };
        (255. * srgb).round() as u8
    }))
}

#[test]
#[ignore = "write the two Lake ray comparisons into OXEL_RAY_OUT"]
fn lake_pairs() -> anyhow::Result<()> {
    let out = std::env::var_os("OXEL_RAY_OUT").expect("output directory");
    let out = std::path::Path::new(&out);
    std::fs::create_dir_all(out)?;
    let palette = palette()?;
    let distances = [2000, 20000];
    let address = |x, y, z| Address::flat(12, [x, y, z]);
    let mut scene = RayScene::new(address(0, 0, 0), PITCH, 0);
    let mut tiles = HashMap::new();
    let extent = |n| {
        let far = *distances.iter().max().expect("views") as f32;
        (0.5 * n as f32 * CONE * far / (16. * PITCH)).ceil() as i128 + 2
    };
    let [w, h] = [WIDTH, HEIGHT].map(extent);
    // Aim at the island and beaches on the Lake map, with identical optics.
    let centre = 25;
    for y in centre - h..centre + h {
        for x in -w..w {
            let tile = Tile::generate(x, y);
            let levels = tile
                .top
                .map(|top| ((top * 128.).round() as i128 - 1).div_euclid(16 * 128));
            let lo = *levels.iter().min().expect("terrain");
            let hi = *levels.iter().max().expect("terrain");
            // Bridge the step where a ray crosses a tile edge below the
            // neighbour's bottommost surface brick.
            for z in lo - 1..=hi {
                scene.insert(
                    address(x, y, z),
                    RayBrick::columns(|i, j| tile.column(i, j, z)),
                );
            }
            tiles.insert((x, y), tile);
        }
    }
    let view = scene.snapshot();
    drop(scene);
    for distance in distances {
        let eye = [0., centre as f32 * 16. * PITCH, distance as f32];
        let mut pair = RgbImage::new(2 * WIDTH, HEIGHT);
        let mut changed = 0;
        let mut rough_delta = 0.;
        let mut counts = [0u32; 5];
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let ray = [
                    (x as f32 + 0.5 - WIDTH as f32 * 0.5) * CONE,
                    (HEIGHT as f32 * 0.5 - y as f32 - 0.5) * CONE,
                    -1.,
                ];
                let cone = CONE / Vec3::from(ray).length();
                let trace = view.ray(eye, ray, cone, distance as f32 * 2.);
                let hit = trace.hit.expect("terrain under every ray");
                let side = hit.side.expect("above terrain");
                let raw = palette[hit.material as usize];
                let mean = filtered(&hit, raw, ray, cone, PITCH, |a, version, side, p, edge| {
                    assert_eq!(version, view.version);
                    let [i, j, k] = a.ijh();
                    counts[edge.ilog2() as usize] += 1;
                    let tile = &tiles[&(i, j)];
                    Some(project(side, p, edge, |[x, y, z]| {
                        let c = tile.column(x, y, k);
                        if (c.height * 128.).round() > (128 * z) as f32 {
                            palette[c.material as usize]
                        } else {
                            SurfaceMean::default()
                        }
                    }))
                });
                // The single-hit probe has no second hit behind a partly
                // occupied face. Use the local material behind its gaps.
                let shown = mean.over(raw);
                let normal = terrain_normal(&tiles, &hit, side);
                let left = shade(raw, normal, side, ray);
                let right = shade(shown, normal, side, ray);
                pair.put_pixel(x, y, left);
                pair.put_pixel(x + WIDTH, y, right);
                changed += u32::from(left != right);
                rough_delta += (sides::roughness(shown) - sides::roughness(raw)).abs();
            }
        }
        assert!(changed > WIDTH * HEIGHT / 100 && rough_delta > 1.);
        println!(
            "{distance} m: {changed} changed pixels, reads by edge 1/2/4/8/16 {counts:?}, mean absolute roughness change {}",
            rough_delta / (WIDTH * HEIGHT) as f32
        );
        pair.save(out.join(format!("lake-sides-{}km.png", distance / 1000)))?;
    }
    Ok(())
}
