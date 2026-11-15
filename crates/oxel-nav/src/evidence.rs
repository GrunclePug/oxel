//! Evidence for `docs/nav.md`: top-down images of built meshes over their
//! input geometry, and build and query timings. Run in release with
//! `cargo test --release -p oxel-nav -- --ignored --nocapture evidence`.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use oxel_core::Rng;
use oxel_core::glam::DVec3;

use crate::testlevel as lvl;
use crate::{
    Area, Config, Edge, Filter, Geometry, NavMesh, OffMeshLink, TileCoord, Waypoint, build_tile,
};

/// An RGB image of a plan view: `s` pixels per metre, world `(x0, z0)` at
/// the top left, +x right and +z down.
struct Img {
    w: usize,
    h: usize,
    x0: f64,
    z0: f64,
    s: f64,
    px: Vec<[f64; 3]>,
    top: Vec<f64>,
}

fn edge_fn(a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> f64 {
    (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
}

impl Img {
    fn new(x0: f64, z0: f64, x1: f64, z1: f64, s: f64) -> Self {
        let w = ((x1 - x0) * s).ceil() as usize;
        let h = ((z1 - z0) * s).ceil() as usize;
        Self {
            w,
            h,
            x0,
            z0,
            s,
            px: vec![[0.06, 0.06, 0.08]; w * h],
            top: vec![f64::NEG_INFINITY; w * h],
        }
    }

    fn to_px(&self, x: f64, z: f64) -> (f64, f64) {
        ((x - self.x0) * self.s, (z - self.z0) * self.s)
    }

    /// Pixels whose centres lie in the plan triangle `p`, with barycentric weights.
    fn cover(&self, p: [DVec3; 3]) -> Vec<(usize, [f64; 3])> {
        let q = p.map(|v| self.to_px(v.x, v.z));
        let area = edge_fn(q[0], q[1], q[2]);
        let mut out = Vec::new();
        if area.abs() < 1e-12 {
            return out;
        }
        let lo = |f: fn(&(f64, f64)) -> f64| {
            q.iter().map(f).fold(f64::MAX, f64::min).floor().max(0.0) as usize
        };
        let hi = |f: fn(&(f64, f64)) -> f64, n: usize| {
            q.iter()
                .map(f)
                .fold(f64::MIN, f64::max)
                .ceil()
                .clamp(0.0, n as f64) as usize
        };
        for y in lo(|v| v.1)..hi(|v| v.1, self.h) {
            for x in lo(|v| v.0)..hi(|v| v.0, self.w) {
                let c = (x as f64 + 0.5, y as f64 + 0.5);
                let w0 = edge_fn(q[1], q[2], c) / area;
                let w1 = edge_fn(q[2], q[0], c) / area;
                let w2 = 1.0 - w0 - w1;
                if w0 >= -1e-9 && w1 >= -1e-9 && w2 >= -1e-9 {
                    out.push((x + y * self.w, [w0, w1, w2]));
                }
            }
        }
        out
    }

    /// Draws the upward-facing input triangles, highest on top: grey
    /// shaded by height and slope, too-steep surfaces red, water blue.
    fn geometry(&mut self, g: &Geometry, cfg: &Config) {
        let steep = oxel_core::libm::cos(f64::from(cfg.max_slope_deg).to_radians());
        let light = DVec3::new(-0.4, 0.8, -0.45).normalize();
        for (t, area) in &g.tris {
            let v = t.map(|i| g.verts[i as usize]);
            let n = (v[1] - v[0]).cross(v[2] - v[0]).normalize_or_zero();
            if n.y <= 1e-6 {
                continue;
            }
            let shade = 0.55 + 0.45 * n.dot(light).max(0.0);
            let col = if *area == Area::WATER {
                [0.12, 0.3, 0.62]
            } else if n.y < steep {
                [0.62 * shade, 0.22 * shade, 0.18 * shade]
            } else {
                let k = (0.32 + 0.05 * (v[0].y + v[1].y + v[2].y) / 3.0).clamp(0.12, 0.8) * shade;
                [k, k, k * 1.05]
            };
            for (i, w) in self.cover(v) {
                let y = w[0] * v[0].y + w[1] * v[1].y + w[2] * v[2].y;
                if y > self.top[i] {
                    self.top[i] = y;
                    self.px[i] = col;
                }
            }
        }
    }

    /// Fills every navmesh polygon over the geometry and outlines it:
    /// walls dark, inner edges light, tile portals magenta.
    fn mesh(&mut self, m: &NavMesh) {
        for t in m.tiles() {
            for (i, p) in t.polys.iter().enumerate() {
                let k = 0.85 + 0.15 * ((i * 7 % 5) as f64 / 4.0);
                let col = match p.area {
                    Area::WALK => [0.25 * k, 0.75 * k, 0.32 * k],
                    Area::WATER => [0.2 * k, 0.7 * k, 0.95 * k],
                    _ => [0.95 * k, 0.7 * k, 0.2 * k],
                };
                for tri in t.detail_triangles(i) {
                    let v = tri.map(|v| t.origin + v.as_dvec3());
                    for (j, _) in self.cover(v) {
                        let o = self.px[j];
                        self.px[j] = [
                            0.5 * o[0] + 0.5 * col[0],
                            0.5 * o[1] + 0.5 * col[1],
                            0.5 * o[2] + 0.5 * col[2],
                        ];
                    }
                }
            }
        }
        for t in m.tiles() {
            for p in &t.polys {
                let n = usize::from(p.count);
                for e in 0..n {
                    let (a, b) = (t.vert_world(p, e), t.vert_world(p, (e + 1) % n));
                    match p.edge(e) {
                        Edge::Wall => self.line(a, b, [0.02, 0.22, 0.06], 1.6),
                        Edge::Poly(_) => self.line(a, b, [0.55, 0.9, 0.6], 0.7),
                        Edge::Portal(_) => self.line(a, b, [0.95, 0.2, 0.85], 1.4),
                    }
                }
            }
        }
    }

    fn line(&mut self, a: DVec3, b: DVec3, col: [f64; 3], thick: f64) {
        let (pa, pb) = (self.to_px(a.x, a.z), self.to_px(b.x, b.z));
        let (dx, dy) = (pb.0 - pa.0, pb.1 - pa.1);
        let len = (dx * dx + dy * dy).sqrt();
        let n = (len * 2.0).ceil().max(1.0) as usize;
        for k in 0..=n {
            let t = k as f64 / n as f64;
            self.dot(
                (pa.0 + (pb.0 - pa.0) * t, pa.1 + (pb.1 - pa.1) * t),
                col,
                thick / 2.0,
            );
        }
    }

    fn dot(&mut self, c: (f64, f64), col: [f64; 3], r: f64) {
        let r = r.max(0.5);
        let (x0, x1) = (
            (c.0 - r).floor().max(0.0) as usize,
            ((c.0 + r).ceil().max(0.0) as usize).min(self.w),
        );
        let (y0, y1) = (
            (c.1 - r).floor().max(0.0) as usize,
            ((c.1 + r).ceil().max(0.0) as usize).min(self.h),
        );
        for y in y0..y1 {
            for x in x0..x1 {
                let (dx, dy) = (x as f64 + 0.5 - c.0, y as f64 + 0.5 - c.1);
                if dx * dx + dy * dy <= r * r {
                    self.px[x + y * self.w] = col;
                }
            }
        }
    }

    fn path(&mut self, w: &[Waypoint]) {
        for p in w.windows(2) {
            self.line(p[0].pos, p[1].pos, [1.0, 0.9, 0.1], 2.6);
        }
        for p in w {
            let c = self.to_px(p.pos.x, p.pos.z);
            self.dot(c, [0.9, 0.1, 0.1], 3.0);
        }
    }

    fn save(&self, name: &str) {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/nav");
        std::fs::create_dir_all(&dir).expect("docs/nav can be created");
        let file = std::fs::File::create(dir.join(name)).expect("image file can be created");
        let mut enc =
            png::Encoder::new(std::io::BufWriter::new(file), self.w as u32, self.h as u32);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let data: Vec<u8> = self
            .px
            .iter()
            .flat_map(|c| c.map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8))
            .collect();
        enc.write_header()
            .expect("png header writes")
            .write_image_data(&data)
            .expect("png data writes");
    }
}

fn add_box(g: &mut Geometry, x0: f64, y0: f64, z0: f64, x1: f64, y1: f64, z1: f64) {
    lvl::add_box(g, DVec3::new(x0, y0, z0), DVec3::new(x1, y1, z1));
}

/// A town of `n` by `n` tiles: open ground, and in each 16 m block a
/// walled house with a doorway, a lintel and a roof, some with an inner
/// wall and doorway, and a few crates along the streets.
fn town(n: i32, seed: u64) -> Geometry {
    let mut g = Geometry::new();
    let size = f64::from(n) * 64.0;
    let p = DVec3::new;
    lvl::quad(
        &mut g,
        [
            p(0.0, 0.0, 0.0),
            p(0.0, 0.0, size),
            p(size, 0.0, size),
            p(size, 0.0, 0.0),
        ],
        Area::WALK,
    );
    let mut rng = Rng::new(seed);
    let blocks = n * 4;
    let (t, wall_h) = (0.3, 3.0);
    for bz in 0..blocks {
        for bx in 0..blocks {
            let (ox, oz) = (f64::from(bx) * 16.0, f64::from(bz) * 16.0);
            let w = 7.0 + 5.0 * rng.unit_f64();
            let d = 7.0 + 5.0 * rng.unit_f64();
            let x0 = ox + 2.0 + (12.0 - w) * rng.unit_f64();
            let z0 = oz + 2.0 + (12.0 - d) * rng.unit_f64();
            let (x1, z1) = (x0 + w, z0 + d);
            let door = 1.0 + (w.min(d) - 3.4) * rng.unit_f64();
            let side = (rng.unit_f64() * 4.0) as u32;
            // Walls: the doorway side in two pieces with a lintel.
            let walls = [
                (x0, z0, x1, z0 + t),
                (x0, z1 - t, x1, z1),
                (x0, z0, x0 + t, z1),
                (x1 - t, z0, x1, z1),
            ];
            for (k, &(a, b, c, e)) in walls.iter().enumerate() {
                if k as u32 == side {
                    let horizontal = k < 2;
                    let (s0, s1) = if horizontal {
                        (a + door, a + door + 1.4)
                    } else {
                        (b + door, b + door + 1.4)
                    };
                    if horizontal {
                        add_box(&mut g, a, 0.0, b, s0, wall_h, e);
                        add_box(&mut g, s1, 0.0, b, c, wall_h, e);
                        add_box(&mut g, s0, 2.2, b, s1, wall_h, e);
                    } else {
                        add_box(&mut g, a, 0.0, b, c, wall_h, s0);
                        add_box(&mut g, a, 0.0, s1, c, wall_h, e);
                        add_box(&mut g, a, 2.2, s0, c, wall_h, s1);
                    }
                } else {
                    add_box(&mut g, a, 0.0, b, c, wall_h, e);
                }
            }
            add_box(
                &mut g,
                x0 - 0.3,
                wall_h,
                z0 - 0.3,
                x1 + 0.3,
                wall_h + 0.3,
                z1 + 0.3,
            );
            if rng.unit_f64() < 0.5 {
                // An inner wall across x with a doorway.
                let xm = x0 + w * 0.5;
                let dz = z0 + 1.0 + (d - 3.4) * rng.unit_f64();
                add_box(&mut g, xm, 0.0, z0, xm + t, wall_h, dz);
                add_box(&mut g, xm, 0.0, dz + 1.2, xm + t, wall_h, z1);
            }
            if rng.unit_f64() < 0.4 {
                let (cx, cz) = (
                    ox + 0.4 + 0.6 * rng.unit_f64(),
                    oz + 2.5 + 10.0 * rng.unit_f64(),
                );
                add_box(&mut g, cx, 0.0, cz, cx + 0.8, 0.8, cz + 0.8);
            }
        }
    }
    g
}

/// The 3 by 3 terrain chunks around a dry chunk with a river from the
/// small test world, as ground triangles and water surfaces.
fn terrain() -> (Geometry, TileCoord) {
    let text = include_str!("../../oxel-terrain/recipes/small.ron");
    let recipe = oxel_terrain::Recipe::parse(text).expect("small recipe parses");
    let world = oxel_terrain::World::generate(&recipe, oxel_terrain::default_threads());
    // The candidate chunk with the most river samples and no sea.
    let mut best = (0usize, TileCoord::new(0, 0));
    for cz in (-20..=20).step_by(2) {
        for cx in (-20..=20).step_by(2) {
            let c = world.chunk(cx, cz);
            if c.water.contains(&oxel_terrain::WaterKind::Sea) {
                continue;
            }
            let rivers = c
                .water
                .iter()
                .filter(|w| **w == oxel_terrain::WaterKind::River)
                .count();
            if rivers > best.0 && rivers < c.water.len() / 4 {
                best = (rivers, TileCoord::new(cx, cz));
            }
        }
    }
    let centre = best.1;
    eprintln!("terrain tile {centre:?}: {} river samples", best.0);
    let mut g = Geometry::new();
    for dz in -1..=1 {
        for dx in -1..=1 {
            let c = world.chunk(centre.x + dx, centre.z + dz);
            let (ox, oz) = c.origin();
            let side = c.side;
            let at = |col: usize, row: usize, y: f64| {
                DVec3::new(ox + col as f64 * c.spacing, y, oz + row as f64 * c.spacing)
            };
            let verts: Vec<DVec3> = (0..side * side)
                .map(|i| at(i % side, i / side, f64::from(c.heights[i])))
                .collect();
            let mut idx = Vec::new();
            for row in 0..side - 1 {
                for col in 0..side - 1 {
                    let i = (row * side + col) as u32;
                    let s = side as u32;
                    idx.push([i, i + s, i + s + 1]);
                    idx.push([i, i + s + 1, i + 1]);
                    let corners = [i, i + 1, i + s, i + s + 1].map(|k| k as usize);
                    let wet: Vec<usize> = corners
                        .into_iter()
                        .filter(|&k| c.water[k] != oxel_terrain::WaterKind::None)
                        .collect();
                    if !wet.is_empty() {
                        let lvl_y = f64::from(c.water_level[wet[0]]);
                        let q = [
                            at(col, row, lvl_y),
                            at(col, row + 1, lvl_y),
                            at(col + 1, row + 1, lvl_y),
                            at(col + 1, row, lvl_y),
                        ];
                        lvl::quad(&mut g, q, Area::WATER);
                    }
                }
            }
            g.add_mesh(&verts, &idx, Area::WALK);
        }
    }
    (g, centre)
}

#[expect(
    clippy::disallowed_methods,
    reason = "timings for docs/nav.md measure wall-clock time"
)]
fn time<T>(runs: usize, mut f: impl FnMut() -> T) -> (Duration, Duration, T) {
    let mut times = Vec::new();
    let mut last = None;
    for _ in 0..runs {
        let t = Instant::now();
        last = Some(f());
        times.push(t.elapsed());
    }
    times.sort();
    (times[0], times[runs / 2], last.expect("at least one run"))
}

fn soup(side: u32) -> Geometry {
    let mut g = Geometry::new();
    let verts: Vec<_> = (0..=side)
        .flat_map(|z| (0..=side).map(move |x| DVec3::new(f64::from(x), 0.0, f64::from(z))))
        .collect();
    let mut tris = Vec::new();
    for z in 0..side {
        for x in 0..side {
            let a = z * (side + 1) + x;
            let b = a + side + 1;
            tris.extend([[a, b, b + 1], [a, b + 1, a + 1]]);
        }
    }
    g.add_mesh(&verts, &tris, Area::WALK);
    g
}

#[test]
#[ignore = "coarse release stage profile"]
fn stage_profile() {
    let cfg = Config::default();
    for _ in 0..3 {
        let g = town(5, 3);
        crate::profile::reset();
        let (_, total, _) = time(1, || {
            for z in 0..5 {
                for x in 0..5 {
                    build_tile(&g.tile_input(TileCoord::new(x, z), &cfg), &cfg)
                        .expect("town builds");
                }
            }
        });
        let stages = crate::profile::report();
        println!("town total {total:?}, stage sum {stages:?}");
    }
    for side in SCALING_SIDES {
        let g = soup(side);
        let coord = TileCoord::new(0, 0);
        let (_, preparation, prepared) = time(1, || g.prepare());
        let (_, indexed, _) = time(20, || prepared.tile_input(coord, &cfg));
        let (_, indexed_bake, _) = time(5, || {
            build_tile(&prepared.tile_input(coord, &cfg), &cfg).expect("prepared soup builds")
        });
        println!(
            "prepared soup {} triangles cold {preparation:?} warm selection {indexed:?} complete bake {indexed_bake:?}",
            g.tris.len()
        );
        let (_, cold, _) = time(1, || g.tile_input(coord, &cfg));
        assert_eq!(prepared.tile_input(coord, &cfg), g.tile_input(coord, &cfg));
        crate::profile::reset();
        let (_, selection, _) = time(20, || g.tile_input(coord, &cfg));
        let (_, bake, _) = time(5, || {
            build_tile(&g.tile_input(coord, &cfg), &cfg).expect("soup builds")
        });
        println!(
            "soup {} triangles cold {cold:?} warm selection {selection:?} complete bake {bake:?}",
            g.tris.len()
        );
        crate::profile::report();
    }
}

#[test]
#[ignore = "full legacy town classification is expensive; run in release"]
fn shared_classification_matches_per_tile() {
    let cfg = Config::default();
    for g in [town(5, 3), soup(65)] {
        let prepared = g.prepare();
        for coord in g.tiles(&cfg) {
            let old = g.tile_input_uncached(coord, &cfg);
            let new = g.tile_input(coord, &cfg);
            assert_eq!(old, new, "{coord:?}");
            assert_eq!(old, prepared.tile_input(coord, &cfg), "prepared {coord:?}");
            assert_eq!(
                build_tile(&old, &cfg).expect("old builds").to_bytes(),
                build_tile(&new, &cfg).expect("new builds").to_bytes()
            );
        }
    }
}

#[test]
fn prepared_selection_matches_mutable_geometry() {
    let cfg = Config::default();
    for mut g in [town(2, 1), soup(17), Geometry::default()] {
        {
            let prepared = g.prepare();
            for coord in g.tiles(&cfg) {
                assert_eq!(prepared.tile_input(coord, &cfg), g.tile_input(coord, &cfg));
            }
            let coord = TileCoord::new(-20, -20);
            assert_eq!(prepared.tile_input(coord, &cfg), g.tile_input(coord, &cfg));
        }
        // Direct vector edits remain possible after dropping the borrowed index.
        for v in &mut g.verts {
            v.x += 100.0;
        }
        let prepared = g.prepare();
        for coord in g.tiles(&cfg) {
            assert_eq!(prepared.tile_input(coord, &cfg), g.tile_input(coord, &cfg));
        }
    }
}

#[test]
#[ignore = "release classification baseline and scaling measurements"]
fn classification_timings() {
    let cfg = Config::default();
    for (name, g) in [
        ("town", town(5, 3)),
        ("soup64", soup(64)),
        ("soup256", soup(256)),
    ] {
        let coords = g.tiles(&cfg);
        let coord = TileCoord::new(0, 0);
        let (_, old, _) = time(1, || g.tile_input_uncached(coord, &cfg));
        let (_, cold, _) = time(1, || g.tile_input(coord, &cfg));
        let (_, warm, _) = time(5, || g.tile_input(coord, &cfg));
        let (_, all_old, _) = time(1, || {
            for &c in &coords {
                g.tile_input_uncached(c, &cfg);
            }
        });
        let (_, all_new, _) = time(1, || {
            for &c in &coords {
                g.tile_input(c, &cfg);
            }
        });
        println!(
            "{name}: {} triangles {} tiles; input old {old:?}, cold {cold:?}, warm {warm:?}; all inputs old {all_old:?}, warm {all_new:?}",
            g.tris.len(),
            coords.len()
        );
    }
}

#[test]
#[ignore = "release complete town bake baseline"]
fn town_bake_comparison() {
    let cfg = Config::default();
    let g = town(5, 3);
    for cached in [false, true] {
        let (_, elapsed, _) = time(1, || {
            let mut mesh = NavMesh::new(&cfg);
            for x in 0..5 {
                for z in 0..5 {
                    let c = TileCoord::new(x, z);
                    let input = if cached {
                        g.tile_input(c, &cfg)
                    } else {
                        g.tile_input_uncached(c, &cfg)
                    };
                    mesh.add_tile(build_tile(&input, &cfg).expect("town builds"));
                }
            }
            mesh
        });
        println!("town complete bake cached={cached}: {elapsed:?}");
    }
}

#[test]
#[ignore = "writes docs/nav images and prints timings; run in release"]
fn evidence() {
    let cfg = Config::default();

    // The test level, its path, and the rebuilt tile with a crate and a ladder.
    let g = lvl::level();
    let mut m = NavMesh::new(&cfg);
    for c in g.tiles(&cfg) {
        m.add_tile(build_tile(&g.tile_input(c, &cfg), &cfg).expect("level builds"));
    }
    let path = m
        .path(lvl::START, lvl::GOAL, &Filter::walking())
        .expect("on mesh");
    let mut img = Img::new(33.0, 43.0, 95.0, 85.0, 12.0);
    img.geometry(&g, &cfg);
    img.mesh(&m);
    img.path(&path.waypoints);
    img.save("level.png");

    let mut g2 = lvl::level();
    lvl::add_box(&mut g2, lvl::CRATE.0, lvl::CRATE.1);
    let changed = TileCoord::new(1, 1);
    m.add_tile(build_tile(&g2.tile_input(changed, &cfg), &cfg).expect("rebuilt tile builds"));
    m.add_link(OffMeshLink {
        start: DVec3::new(83.4, 0.0, 60.0),
        end: DVec3::new(84.6, 3.0, 60.0),
        radius: 0.5,
        bidirectional: true,
        area: Area::GAME,
        id: 1,
    });
    let mut img = Img::new(33.0, 43.0, 95.0, 85.0, 12.0);
    img.geometry(&g2, &cfg);
    img.mesh(&m);
    for (a, b) in [
        (DVec3::new(76.0, 0.0, 60.0), DVec3::new(90.0, 3.0, 60.0)),
        (DVec3::new(77.0, 0.0, 68.5), DVec3::new(83.0, 0.0, 68.5)),
    ] {
        img.path(&m.path(a, b, &Filter::walking()).expect("on mesh").waypoints);
    }
    img.line(
        DVec3::new(83.4, 0.0, 60.0),
        DVec3::new(84.6, 3.0, 60.0),
        [1.0, 0.5, 0.0],
        3.0,
    );
    img.save("level-rebuilt.png");

    // A 5 by 5 tile town: one tile's build time, the whole town, a 300 m path.
    let town = town(5, 3);
    let (_, cold, _) = time(1, || town.tile_input(TileCoord::new(2, 2), &cfg));
    println!("town cold classification and selection: {cold:?}");
    let inputs: Vec<_> = town
        .tiles(&cfg)
        .into_iter()
        .filter(|c| c.x >= 0 && c.z >= 0 && c.x < 5 && c.z < 5)
        .collect();
    let (tmin, tmed, tile) = time(5, || {
        build_tile(&town.tile_input(TileCoord::new(2, 2), &cfg), &cfg).expect("town tile builds")
    });
    println!(
        "town tile (2, 2): {} input triangles, {} polygons, build min {tmin:?} median {tmed:?}",
        town.tile_input(TileCoord::new(2, 2), &cfg).tris.len(),
        tile.polys.len()
    );
    let (all, _, tm) = time(1, || {
        let town = town.clone(); // Include the first classification in the full bake.
        let mut tm = NavMesh::new(&cfg);
        for &c in &inputs {
            tm.add_tile(build_tile(&town.tile_input(c, &cfg), &cfg).expect("town builds"));
        }
        tm
    });
    println!("town of {} tiles: {all:?}", inputs.len());
    let (a, b) = (DVec3::new(8.0, 0.0, 16.0), DVec3::new(304.0, 0.0, 112.0));
    let (qmin, qmed, tp) = time(50, || tm.path(a, b, &Filter::walking()).expect("on mesh"));
    let len: f64 = tp
        .waypoints
        .windows(2)
        .map(|w| w[0].pos.distance(w[1].pos))
        .sum();
    assert!(tp.corridor.complete, "the town path is complete");
    println!(
        "town path {a} to {b}: {len:.1} m, {} polygons, {} waypoints, query min {qmin:?} median {qmed:?}",
        tp.corridor.polys.len(),
        tp.waypoints.len()
    );
    let mut img = Img::new(0.0, 0.0, 320.0, 320.0, 3.0);
    img.geometry(&town, &cfg);
    img.mesh(&tm);
    img.path(&tp.waypoints);
    img.save("town.png");
    let mut img = Img::new(128.0, 128.0, 192.0, 192.0, 10.0);
    img.geometry(&town, &cfg);
    img.mesh(&tm);
    img.save("town-tile.png");

    // A terrain tile with a river.
    let (tg, centre) = terrain();
    let input = tg.tile_input(centre, &cfg);
    let (tmin, tmed, tile) = time(5, || build_tile(&input, &cfg).expect("terrain tile builds"));
    println!(
        "terrain tile {centre:?}: {} input triangles, {} polygons, build min {tmin:?} median {tmed:?}",
        input.tris.len(),
        tile.polys.len()
    );
    let mut tm = NavMesh::new(&cfg);
    tm.add_tile(tile);
    let o = centre.origin(64.0);
    let mut img = Img::new(o.x, o.z, o.x + 64.0, o.z + 64.0, 8.0);
    img.geometry(&tg, &cfg);
    img.mesh(&tm);
    let mut rng = Rng::new(5);
    let (sr, sp) = tm
        .random_point(&Filter::walking(), &mut rng)
        .expect("terrain has ground");
    for _ in 0..6 {
        if let Some((_, q)) = tm.random_point_around(sr, sp, 40.0, &Filter::walking(), &mut rng) {
            img.path(
                &tm.path(sp, q, &Filter::walking())
                    .expect("on mesh")
                    .waypoints,
            );
        }
    }
    img.save("terrain.png");
}

// WP-0084 reference is compiled only with this test module.
#[path = "heightfield_reference.rs"]
mod rasterizer_reference;

#[test]
#[ignore = "full WP-0084 rasterizer comparison; run in release"]
fn rasterizer_matches_wp0084_every_tile() {
    let cfg = Config::default();
    for (name, g) in [
        ("town", town(5, 3)),
        ("soup66", soup(66)),
        ("soup128", soup(128)),
        ("soup256", soup(256)),
        ("tilted66", tilted(soup(66))),
        ("roofs", crate::heightfield::tests::roofs(false)),
        ("roofs_extra", crate::heightfield::tests::roofs(true)),
    ] {
        let prepared = g.prepare();
        let mut filled = 0;
        for coord in g.tiles(&cfg) {
            let input = prepared.tile_input(coord, &cfg);
            let mut current = crate::heightfield::Heightfield::new(&cfg);
            let mut reference = rasterizer_reference::Heightfield::new(&cfg);
            current.rasterize(&input, &cfg);
            reference.rasterize(&input, &cfg);
            assert_eq!(current.columns.len(), reference.columns.len());
            filled += current.columns.iter().filter(|c| !c.is_empty()).count();
            for (column, (a, b)) in current.columns.iter().zip(&reference.columns).enumerate() {
                let a: Vec<_> = a.iter().map(|s| (s.smin, s.smax, s.area)).collect();
                let b: Vec<_> = b.iter().map(|s| (s.smin, s.smax, s.area)).collect();
                assert_eq!(a, b, "{name} {coord:?} column {column}");
            }
        }
        assert!(filled > 0, "{name} rasterized no spans");
    }
}

/// `g` tilted on both horizontal axes, so spans fall across many cell heights.
fn tilted(mut g: Geometry) -> Geometry {
    for v in &mut g.verts {
        v.y += 0.3 * v.x + 0.1 * v.z;
    }
    g
}

const SCALING_SIDES: [u32; 3] = [66, 128, 256];

#[test]
fn scaling_padded_tile_input_is_identical() {
    let cfg = Config::default();
    let coord = TileCoord::new(0, 0);
    let expected = soup(SCALING_SIDES[0]).prepare().tile_input(coord, &cfg);
    assert!(!expected.tris.is_empty());
    for side in SCALING_SIDES {
        assert_eq!(
            expected,
            soup(side).prepare().tile_input(coord, &cfg),
            "side {side}"
        );
    }
}

#[test]
#[ignore = "same-run release terrain scaling measurements"]
fn scaling_timings() {
    let cfg = Config::default();
    let coord = TileCoord::new(0, 0);
    println!(
        "load before: {}",
        std::fs::read_to_string("/proc/loadavg").expect("Linux load average")
    );
    for side in SCALING_SIDES {
        let g = soup(side);
        let (_, cold, prepared) = time(3, || g.prepare());
        let (_, selection, _) = time(31, || prepared.tile_input(coord, &cfg));
        let (minimum, bake, _) = time(31, || {
            build_tile(&prepared.tile_input(coord, &cfg), &cfg).expect("soup builds")
        });
        println!(
            "side {side}, {} triangles: preparation {cold:?}, selection {selection:?}, bake median {bake:?}, min {minimum:?}",
            g.tris.len()
        );
    }
    println!(
        "load after: {}",
        std::fs::read_to_string("/proc/loadavg").expect("Linux load average")
    );
}
