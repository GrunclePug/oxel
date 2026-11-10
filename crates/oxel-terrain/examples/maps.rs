//! Builds a world and writes its maps: shaded relief, water, biomes and
//! chunk previews, plus timings and statistics on stdout.
//!
//! cargo run --release -p oxel-terrain --example maps -- [recipe.ron] [out dir] [--fresh] [--edit 'old|new']...
//!
//! Defaults: `recipes/isle.ron`, `docs/terrain/`. The global grid is cached
//! in `target/oxel-terrain/`; `--fresh` regenerates it and times that.
//! `--edit` replaces text in the recipe first, to try variants.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use oxel_terrain::{Biome, CellKind, WaterKind, World};

#[expect(
    clippy::disallowed_methods,
    reason = "timing a tool run, not simulation"
)]
fn now() -> Instant {
    Instant::now()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = crate_dir.join("../..");
    let mut fresh = false;
    let mut edits = Vec::new();
    let mut paths = Vec::new();
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--fresh" => fresh = true,
            "--edit" => edits.push(it.next().ok_or("--edit needs 'old|new'")?),
            _ => paths.push(a),
        }
    }
    let recipe_path = paths
        .first()
        .map_or_else(|| crate_dir.join("recipes/isle.ron"), PathBuf::from);
    let out = paths
        .get(1)
        .map_or_else(|| root.join("docs/terrain"), PathBuf::from);
    let mut text = std::fs::read_to_string(&recipe_path)?;
    // Each edit replaces recipe text, for trying variants without new files.
    for e in &edits {
        let (old, new) = e.split_once('|').ok_or("--edit needs 'old|new'")?;
        if !text.contains(old) {
            return Err(format!("--edit: {old:?} not in the recipe").into());
        }
        text = text.replacen(old, new, 1);
    }
    let recipe = oxel_terrain::Recipe::parse(&text)?;
    let threads = oxel_terrain::default_threads();
    let cache = root.join("target/oxel-terrain");

    let t = now();
    let world = if fresh {
        World::generate(&recipe, threads)
    } else {
        World::load_or_generate(&recipe, &cache, threads)?.0
    };
    let global = t.elapsed();
    println!(
        "{}: {} x {} cells of {} m, {} threads, global grid {} in {:.2} s",
        recipe.name,
        world.n,
        world.n,
        world.cell,
        threads,
        if fresh {
            "generated"
        } else {
            "loaded or generated"
        },
        global.as_secs_f64()
    );
    stats(&world);
    std::fs::create_dir_all(&out)?;
    write_png(&out.join("relief.png"), world.n, world.n, &relief(&world))?;
    write_png(&out.join("water.png"), world.n, world.n, &water(&world))?;
    write_png(&out.join("biome.png"), world.n, world.n, &biomes(&world))?;
    chunk_timing(&world);
    previews(&world, &out)?;
    Ok(())
}

fn stats(w: &World) {
    let len = w.n * w.n;
    let land = (0..len).filter(|&i| w.kind[i] != CellKind::Ocean).count();
    let rivers = (0..len).filter(|&i| w.river_width[i] > 0.0).count();
    let top = (0..len).map(|i| w.height[i]).fold(f32::MIN, f32::max);
    let biggest = (0..len).map(|i| w.flow_km2[i]).fold(0.0, f32::max);
    let cell_km2 = w.cell * w.cell / 1e6;
    println!(
        "land {:.0} km², highest {:.0} m, river cells {} ({:.0} km of channel), largest catchment {:.0} km², {} lakes",
        land as f64 * cell_km2,
        top,
        rivers,
        rivers as f64 * w.cell / 1000.0,
        biggest,
        w.lakes.len()
    );
    if let Some(v) = &w.recipe.volcano {
        // Heights along a line west to east through the volcano.
        let mut line = String::new();
        for f in [
            -1.2, -0.75, -0.5, -0.25, -0.1, 0.0, 0.1, 0.25, 0.5, 0.75, 1.2,
        ] {
            let x = v.centre.0 + f * v.radius_m;
            if let Some(i) = w.cell_at(x, v.centre.1) {
                line.push_str(&format!(" {:+.2}R:{:.0}", f, w.height[i]));
            }
        }
        println!(
            "volcano profile (crater radius {:.2}R):{line}",
            v.crater_radius_m / v.radius_m
        );
    }
    for (k, l) in w.lakes.iter().enumerate() {
        let (x, z) = w.cell_centre(l.outlet as usize);
        println!(
            "  lake {k}: level {:.1} m, {:.2} km², outlet at ({x:.0}, {z:.0})",
            l.level,
            f64::from(l.cells) * cell_km2
        );
    }
}

fn chunk_timing(w: &World) {
    let (lo, hi) = w.chunk_range();
    let mid = (lo + hi) / 2;
    let coords: Vec<(i32, i32)> = (0..8)
        .flat_map(|j| (0..8).map(move |i| (mid - 4 + i, mid - 12 + j)))
        .collect();
    let t = now();
    let mut samples = 0;
    for &(cx, cz) in &coords {
        samples += w.chunk(cx, cz).heights.len();
    }
    let one = t.elapsed() / u32::try_from(coords.len()).expect("64 chunks");
    let t = now();
    let many = w.chunks(&coords, oxel_terrain::default_threads());
    let par = t.elapsed();
    println!(
        "chunk: {:.2} ms each on one thread ({} samples), {} chunks in {:.1} ms on all threads",
        ms(one),
        samples / coords.len(),
        many.len(),
        ms(par)
    );
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn write_png(
    path: &Path,
    w: usize,
    h: usize,
    rgb: &[u8],
) -> Result<(), Box<dyn std::error::Error>> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut enc = png::Encoder::new(file, u32::try_from(w)?, u32::try_from(h)?);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::High);
    enc.write_header()?.write_image_data(rgb)?;
    println!("wrote {}", path.display());
    Ok(())
}

/// Lambert shade of cell `i` under a north-west sun, 0 to 1.
fn shade(w: &World, i: usize, exaggerate: f64) -> f64 {
    let n = w.n;
    let (r, c) = (i / n, i % n);
    let at = |r: usize, c: usize| f64::from(w.height[r * n + c].max(w.recipe.sea_level_m as f32));
    let dx = (at(r, (c + 1).min(n - 1)) - at(r, c.saturating_sub(1))) / (2.0 * w.cell) * exaggerate;
    let dz = (at((r + 1).min(n - 1), c) - at(r.saturating_sub(1), c)) / (2.0 * w.cell) * exaggerate;
    let len = (dx * dx + 1.0 + dz * dz).sqrt();
    let (lx, ly, lz) = (-0.5, 0.707, -0.5);
    ((-dx * lx + ly - dz * lz) / len).clamp(0.0, 1.0)
}

fn lerp3(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn push(out: &mut Vec<u8>, c: [f64; 3]) {
    for v in c {
        out.push(v.clamp(0.0, 255.0) as u8);
    }
}

fn hypsometric(h: f64, peak: f64) -> [f64; 3] {
    let stops: [(f64, [f64; 3]); 6] = [
        (0.0, [92.0, 128.0, 72.0]),
        (0.08, [128.0, 150.0, 88.0]),
        (0.25, [168.0, 160.0, 110.0]),
        (0.45, [150.0, 125.0, 100.0]),
        (0.7, [140.0, 135.0, 130.0]),
        (0.9, [245.0, 245.0, 250.0]),
    ];
    let t = h / peak;
    for k in 1..stops.len() {
        if t < stops[k].0 {
            let (a, b) = (stops[k - 1], stops[k]);
            return lerp3(a.1, b.1, (t - a.0) / (b.0 - a.0));
        }
    }
    stops[stops.len() - 1].1
}

fn relief(w: &World) -> Vec<u8> {
    let mut out = Vec::with_capacity(w.n * w.n * 3);
    let peak = w.recipe.peak_m;
    for i in 0..w.n * w.n {
        let s = shade(w, i, 1.5);
        let h = f64::from(w.height[i]) - w.recipe.sea_level_m;
        let c = match w.kind[i] {
            CellKind::Ocean => lerp3([120.0, 170.0, 200.0], [30.0, 60.0, 110.0], -h / 150.0),
            CellKind::Lake => [70.0, 120.0, 180.0],
            CellKind::Land => {
                let base = hypsometric(h, peak);
                let k = 0.35 + 0.85 * s;
                [base[0] * k, base[1] * k, base[2] * k]
            }
        };
        push(&mut out, c);
    }
    out
}

fn water(w: &World) -> Vec<u8> {
    let mut out = Vec::with_capacity(w.n * w.n * 3);
    for i in 0..w.n * w.n {
        let s = shade(w, i, 1.5);
        let c = match w.kind[i] {
            CellKind::Ocean => [40.0, 80.0, 140.0],
            CellKind::Lake => [40.0, 110.0, 200.0],
            CellKind::Land if w.river_width[i] > 0.0 => {
                let t = (oxel_core::libm::log10(f64::from(w.flow_km2[i])) + 0.3) / 2.5;
                lerp3([120.0, 170.0, 230.0], [20.0, 60.0, 190.0], t)
            }
            CellKind::Land => {
                let g = 150.0 + 100.0 * s;
                [g, g, g * 0.97]
            }
        };
        push(&mut out, c);
    }
    out
}

fn biome_colour(b: Biome) -> [f64; 3] {
    match b {
        Biome::Ocean => [40.0, 80.0, 140.0],
        Biome::Lake => [50.0, 115.0, 200.0],
        Biome::Beach => [225.0, 210.0, 160.0],
        Biome::Grassland => [130.0, 175.0, 80.0],
        Biome::Steppe => [190.0, 180.0, 110.0],
        Biome::Forest => [45.0, 105.0, 50.0],
        Biome::Wetland => [80.0, 140.0, 120.0],
        Biome::Alpine => [145.0, 135.0, 125.0],
        Biome::Snow => [245.0, 245.0, 250.0],
        Biome::Volcanic => [70.0, 45.0, 45.0],
    }
}

fn biomes(w: &World) -> Vec<u8> {
    let mut out = Vec::with_capacity(w.n * w.n * 3);
    for i in 0..w.n * w.n {
        let b = biome_colour(w.biome[i]);
        let k = if w.kind[i] == CellKind::Land {
            0.55 + 0.6 * shade(w, i, 1.5)
        } else {
            1.0
        };
        let mut c = [b[0] * k, b[1] * k, b[2] * k];
        if w.kind[i] == CellKind::Land && w.river_width[i] > 0.0 && w.flow_km2[i] > 4.0 {
            c = [40.0, 90.0, 190.0];
        }
        push(&mut out, c);
    }
    out
}

const SURFACE_RGB: [[f64; 3]; oxel_terrain::SURFACES] = [
    [125.0, 118.0, 110.0], // rock
    [160.0, 150.0, 135.0], // scree
    [100.0, 140.0, 62.0],  // grass
    [48.0, 88.0, 42.0],    // forest
    [215.0, 200.0, 155.0], // sand
    [242.0, 244.0, 250.0], // snow
    [112.0, 100.0, 80.0],  // bed
    [55.0, 42.0, 40.0],    // lava
    [92.0, 86.0, 84.0],    // ash
];

/// Renders a 4 x 4 chunk block whose corner chunk is `(cx, cz)`.
fn tile(w: &World, cx: i32, cz: i32) -> (usize, Vec<u8>) {
    let coords: Vec<(i32, i32)> = (0..4)
        .flat_map(|j| (0..4).map(move |i| (cx + i, cz + j)))
        .collect();
    let chunks = w.chunks(&coords, oxel_terrain::default_threads());
    let per = chunks[0].side - 1;
    let size = per * 4;
    let mut img = vec![0u8; size * size * 3];
    for (k, c) in chunks.iter().enumerate() {
        let (bi, bj) = (k % 4, k / 4);
        for j in 0..per {
            for i in 0..per {
                let s = j * c.side + i;
                let n = c.normals[s];
                let light = (-0.5 * f64::from(n[0]) + 0.707 * f64::from(n[1])
                    - 0.5 * f64::from(n[2]))
                .clamp(0.0, 1.0);
                let mut col = [0.0; 3];
                for (m, rgb) in c.masks[s].iter().zip(SURFACE_RGB) {
                    for ch in 0..3 {
                        col[ch] += f64::from(*m) / 255.0 * rgb[ch];
                    }
                }
                let k = 0.5 + 0.7 * light;
                col = col.map(|v| v * k);
                if c.water[s] != WaterKind::None {
                    let depth = f64::from(c.water_level[s] - c.heights[s]);
                    let deep = match c.water[s] {
                        WaterKind::Sea => [25.0, 70.0, 120.0],
                        _ => [35.0, 90.0, 150.0],
                    };
                    col = lerp3(col, deep, 0.45 + depth / 6.0);
                }
                let o = ((bj * per + j) * size + bi * per + i) * 3;
                for ch in 0..3 {
                    img[o + ch] = col[ch].clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
    (size, img)
}

fn previews(w: &World, out: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let len = w.n * w.n;
    let land_river = |i: usize| w.kind[i] == CellKind::Land && w.river_width[i] > 0.0;
    // A mid-size river in a valley, the highest peak, the largest river
    // mouth, and the volcano's summit.
    let valley = (0..len)
        .filter(|&i| {
            land_river(i) && w.flow_km2[i] > 2.0 && w.flow_km2[i] < 60.0 && w.height[i] > 60.0
        })
        .max_by(|&a, &b| w.height[a].total_cmp(&w.height[b]));
    let peak = (0..len).max_by(|&a, &b| w.height[a].total_cmp(&w.height[b]));
    let mouth = (0..len)
        .filter(|&i| land_river(i) && w.kind[w.receiver[i] as usize] == CellKind::Ocean)
        .max_by(|&a, &b| w.flow_km2[a].total_cmp(&w.flow_km2[b]));
    // The volcano tile sits on the crater's southern rim: crater floor above,
    // outer flank below.
    let volcano = w
        .recipe
        .volcano
        .as_ref()
        .and_then(|v| w.cell_at(v.centre.0, v.centre.1 + v.crater_radius_m));
    let mut tiles = Vec::new();
    for (name, cell) in [
        ("valley", valley),
        ("peak", peak),
        ("river mouth", mouth),
        ("volcano", volcano),
    ] {
        let Some(i) = cell else { continue };
        let (x, z) = w.cell_centre(i);
        let cx = (x / 64.0).floor() as i32 - 2;
        let cz = (z / 64.0).floor() as i32 - 2;
        println!(
            "preview {name}: chunks ({cx}, {cz}) to ({}, {}), centre ({x:.0}, {z:.0})",
            cx + 3,
            cz + 3
        );
        tiles.push(tile(w, cx, cz));
    }
    let size = tiles[0].0;
    let width = size * tiles.len();
    let mut img = vec![0u8; width * size * 3];
    for (t, (_, data)) in tiles.iter().enumerate() {
        for row in 0..size {
            let dst = (row * width + t * size) * 3;
            img[dst..dst + size * 3].copy_from_slice(&data[row * size * 3..(row + 1) * size * 3]);
        }
    }
    write_png(&out.join("chunks.png"), width, size, &img)
}
