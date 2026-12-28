//! Builds a world and writes its maps: shaded relief, water, biomes and
//! chunk previews, plus timings and statistics on stdout.
//!
//! cargo run --release -p oxel-landscape --example maps -- [recipe.ron] [out dir] [--fresh] [--edit 'old|new']...
//!
//! Defaults: `recipes/isle.ron`, `target/terrain-maps/`. The global grid is cached
//! in `target/oxel-landscape/`; `--fresh` regenerates it and times that.
//! `--edit` replaces text in the recipe first, to try variants.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use oxel_landscape::{Biome, CellKind, RoadKind, WaterKind, World};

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
        .map_or_else(|| root.join("target/terrain-maps"), PathBuf::from);
    let mut text = std::fs::read_to_string(&recipe_path)?;
    // Each edit replaces recipe text, for trying variants without new files.
    for e in &edits {
        let (old, new) = e.split_once('|').ok_or("--edit needs 'old|new'")?;
        if !text.contains(old) {
            return Err(format!("--edit: {old:?} not in the recipe").into());
        }
        text = text.replacen(old, new, 1);
    }
    let recipe = oxel_landscape::Recipe::parse(&text)?;
    let threads = oxel_landscape::default_threads();
    let cache = root.join("target/oxel-landscape");

    let t = now();
    let world = if fresh {
        World::try_generate(&recipe, threads)?
    } else {
        World::load_or_generate(&recipe, &cache, threads)?.0
    };
    let global = t.elapsed();
    println!(
        "{}: {} x {} cells of {} m, {} threads, global grid {} in {:.2} s",
        recipe.name,
        world.nx,
        world.nz,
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
    write_png(&out.join("relief.png"), world.nx, world.nz, &relief(&world))?;
    write_png(&out.join("water.png"), world.nx, world.nz, &water(&world))?;
    write_png(&out.join("biome.png"), world.nx, world.nz, &biomes(&world))?;
    write_png(
        &out.join("overview.png"),
        world.nx,
        world.nz,
        &overview(&world),
    )?;
    chunk_timing(&world);
    previews(&world, &out)?;
    Ok(())
}

fn stats(w: &World) {
    let len = w.nx * w.nz;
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
    let total_road_km: f64 = w
        .roads
        .iter()
        .map(|r| {
            r.points
                .windows(2)
                .map(|w| oxel_core::libm::hypot(w[1][0] - w[0][0], w[1][2] - w[0][2]))
                .sum::<f64>()
        })
        .sum::<f64>()
        / 1000.0;
    let pinned_count = w.recipe.settlements.pinned.len();
    println!(
        "settlements: {} sites ({} pinned), {} roads ({:.1} km total), {} bridges",
        w.sites.len(),
        pinned_count,
        w.roads.len(),
        total_road_km,
        w.bridges.len(),
    );
    for s in &w.sites {
        // Nearest sea, lake or river cell, to judge where a site sits.
        let water = (0..len)
            .filter(|&i| w.kind[i] != CellKind::Land || w.river_width[i] > 0.0)
            .map(|i| {
                let (x, z) = w.cell_centre(i);
                oxel_core::libm::hypot(x - s.centre.0, z - s.centre.1)
            })
            .fold(f64::MAX, f64::min);
        println!(
            "  site {:10} ({:7}): centre ({:6.0}, {:6.0}), radius {:3.0} m, blend {:3.0} m, platform {:.1} m, water {:.0} m away",
            s.name, s.kind, s.centre.0, s.centre.1, s.radius_m, s.blend_m, s.platform_height, water
        );
    }
    for (k, r) in w.roads.iter().enumerate() {
        let (lo, hi) = r.points.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| {
            (lo.min(p[1]), hi.max(p[1]))
        });
        let longest = r.bridges.iter().map(|b| b.length_m).fold(0.0, f64::max);
        // Deepest cut or fill and least height above water, off bridges and pads.
        let (mut cut, mut dry) = (0.0f64, f64::MAX);
        for (i, p) in r.points.iter().enumerate() {
            let on_bridge = r.on_bridge(i) || (i > 0 && r.on_bridge(i - 1));
            let on_pad = w.sites.iter().any(|s| {
                oxel_core::libm::hypot(p[0] - s.centre.0, p[2] - s.centre.1) <= s.radius_m
            });
            if on_bridge || on_pad {
                continue;
            }
            cut = cut.max((p[1] - w.ground_height_at(p[0], p[2])).abs());
            if let Some(s) = w.water_surface_at(p[0], p[2]) {
                dry = dry.min(p[1] - s);
            }
        }
        let length: f64 = r
            .points
            .windows(2)
            .map(|q| oxel_core::libm::hypot(q[1][0] - q[0][0], q[1][2] - q[0][2]))
            .sum();
        println!(
            "  road {k}: {:?}, {:.0} m, {:.0} to {:.0} m high, {} bridges (longest {:.0} m), deepest cut or fill {:.2} m, {}, {} switchbacks",
            r.kind,
            length,
            lo,
            hi,
            r.bridges.len(),
            longest,
            cut,
            if dry == f64::MAX {
                "no water beside it".to_string()
            } else {
                format!("at least {dry:.2} m above water")
            },
            oxel_landscape::switchbacks(r).len()
        );
    }
}

fn chunk_timing(w: &World) {
    let (lox, hix) = w.chunk_range_x();
    let (loz, hiz) = w.chunk_range_z();
    let mid_x = (lox + hix) / 2;
    let mid_z = (loz + hiz) / 2;
    let coords: Vec<(i32, i32)> = (0..8)
        .flat_map(|j| (0..8).map(move |i| (mid_x - 4 + i, mid_z - 4 + j)))
        .collect();
    let t = now();
    let mut samples = 0;
    for &(cx, cz) in &coords {
        samples += w.chunk(cx, cz).heights.len();
    }
    let one = t.elapsed() / u32::try_from(coords.len()).expect("64 chunks");
    let t = now();
    let many = w.chunks(&coords, oxel_landscape::default_threads());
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
    let (nx, nz) = (w.nx, w.nz);
    let (r, c) = (i / nx, i % nx);
    let at = |r: usize, c: usize| f64::from(w.height[r * nx + c].max(w.recipe.sea_level_m as f32));
    let dx =
        (at(r, (c + 1).min(nx - 1)) - at(r, c.saturating_sub(1))) / (2.0 * w.cell) * exaggerate;
    let dz =
        (at((r + 1).min(nz - 1), c) - at(r.saturating_sub(1), c)) / (2.0 * w.cell) * exaggerate;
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

fn draw_overlay(w: &World, out: &mut [u8]) {
    let nx = w.nx as isize;
    let nz = w.nz as isize;
    let mut set_px = |c: isize, r: isize, col: [f64; 3], alpha: f64| {
        if c >= 0 && c < nx && r >= 0 && r < nz {
            let o = (r as usize * w.nx + c as usize) * 3;
            for ch in 0..3 {
                let existing = f64::from(out[o + ch]);
                let blended = existing * (1.0 - alpha) + col[ch] * alpha;
                out[o + ch] = blended.clamp(0.0, 255.0) as u8;
            }
        }
    };

    // Draw roads
    for road in &w.roads {
        let (col, radius) = match road.kind {
            RoadKind::Main => ([235.0, 175.0, 90.0], 1isize),
            RoadKind::Path => ([200.0, 160.0, 105.0], 0isize),
        };
        for window in road.points.windows(2) {
            let (p0, p1) = (window[0], window[1]);
            let dist = oxel_core::libm::hypot(p1[0] - p0[0], p1[2] - p0[2]);
            let steps = ((dist / (w.cell * 0.4)).ceil() as usize).max(1);
            for s in 0..=steps {
                let t = s as f64 / steps as f64;
                let x = p0[0] + (p1[0] - p0[0]) * t;
                let z = p0[2] + (p1[2] - p0[2]) * t;
                let c = ((x + w.half_x) / w.cell).round() as isize;
                let r = ((z + w.half_z) / w.cell).round() as isize;
                for dr in -radius..=radius {
                    for dc in -radius..=radius {
                        if dr * dr + dc * dc <= radius * radius {
                            set_px(c + dc, r + dr, col, 0.9);
                        }
                    }
                }
            }
        }
    }

    // Draw bridges
    for bridge in &w.bridges {
        let (p0, p1) = (bridge.from, bridge.to);
        let dist = oxel_core::libm::hypot(p1.0 - p0.0, p1.1 - p0.1);
        let steps = ((dist / (w.cell * 0.3)).ceil() as usize).max(1);
        let col = [215.0, 60.0, 45.0];
        for s in 0..=steps {
            let t = s as f64 / steps as f64;
            let x = p0.0 + (p1.0 - p0.0) * t;
            let z = p0.1 + (p1.1 - p0.1) * t;
            let c = ((x + w.half_x) / w.cell).round() as isize;
            let r = ((z + w.half_z) / w.cell).round() as isize;
            for dr in -1..=1 {
                for dc in -1..=1 {
                    set_px(c + dc, r + dr, col, 1.0);
                }
            }
        }
    }

    // Draw settlement sites
    for site in &w.sites {
        let sc = ((site.centre.0 + w.half_x) / w.cell).round() as isize;
        let sr = ((site.centre.1 + w.half_z) / w.cell).round() as isize;
        let ring_r = (site.radius_m / w.cell).round() as isize;

        // Platform footprint ring
        let ring_col = [255.0, 240.0, 160.0];
        let num_pts = 120;
        for k in 0..num_pts {
            let theta = k as f64 * (std::f64::consts::PI * 2.0 / num_pts as f64);
            let dc = (ring_r as f64 * oxel_core::libm::cos(theta)).round() as isize;
            let dr = (ring_r as f64 * oxel_core::libm::sin(theta)).round() as isize;
            set_px(sc + dc, sr + dr, ring_col, 0.75);
        }

        // Marker dot: color by settlement kind
        let fill_col = match site.kind.as_str() {
            "city" => [235.0, 45.0, 35.0],     // Crimson
            "town" => [245.0, 130.0, 25.0],    // Orange
            "village" => [250.0, 215.0, 40.0], // Gold
            _ => [50.0, 195.0, 165.0],         // Teal
        };
        let marker_r: isize = if site.kind == "city" {
            3
        } else if site.kind == "town" {
            2
        } else {
            1
        };
        for dr in -(marker_r + 1)..=(marker_r + 1) {
            for dc in -(marker_r + 1)..=(marker_r + 1) {
                let d2 = dr * dr + dc * dc;
                if d2 <= (marker_r + 1) * (marker_r + 1) {
                    if d2 > marker_r * marker_r {
                        set_px(sc + dc, sr + dr, [25.0, 25.0, 25.0], 1.0);
                    } else {
                        set_px(sc + dc, sr + dr, fill_col, 1.0);
                    }
                }
            }
        }
    }
}

fn relief(w: &World) -> Vec<u8> {
    let len = w.nx * w.nz;
    let mut out = Vec::with_capacity(len * 3);
    let peak = w.recipe.peak_m;
    for i in 0..len {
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
    draw_overlay(w, &mut out);
    out
}

fn water(w: &World) -> Vec<u8> {
    let len = w.nx * w.nz;
    let mut out = Vec::with_capacity(len * 3);
    for i in 0..len {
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
        Biome::Volcanic => [64.0, 48.0, 48.0],
        Biome::Desert => [228.0, 185.0, 102.0],
        Biome::Badlands => [156.0, 84.0, 58.0],
    }
}

fn biomes(w: &World) -> Vec<u8> {
    let len = w.nx * w.nz;
    let mut out = Vec::with_capacity(len * 3);
    for i in 0..len {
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

/// Combined atlas: shaded biomes, ocean bathymetry, rivers, roads, bridges and settlements.
fn overview(w: &World) -> Vec<u8> {
    let len = w.nx * w.nz;
    let mut out = Vec::with_capacity(len * 3);
    for i in 0..len {
        let h = f64::from(w.height[i]) - w.recipe.sea_level_m;
        let c = match w.kind[i] {
            CellKind::Ocean => lerp3([95.0, 148.0, 178.0], [24.0, 52.0, 92.0], -h / 160.0),
            CellKind::Lake => [48.0, 128.0, 198.0],
            CellKind::Land => {
                let b = biome_colour(w.biome[i]);
                let k = 0.42 + 0.78 * shade(w, i, 2.0);
                let mut c = [b[0] * k, b[1] * k, b[2] * k];
                if w.lava[i] > 0.5 {
                    c = lerp3(c, [220.0, 75.0, 28.0], 0.7);
                }
                if w.river_width[i] > 0.0 && w.flow_km2[i] > 1.5 {
                    let t =
                        (oxel_core::libm::log10(f64::from(w.flow_km2[i])) / 2.2).clamp(0.25, 1.0);
                    c = lerp3(c, [46.0, 112.0, 196.0], t);
                }
                c
            }
        };
        push(&mut out, c);
    }
    draw_overlay(w, &mut out);
    out
}

const SURFACE_RGB: [[f64; 3]; oxel_landscape::SURFACES] = [
    [125.0, 118.0, 110.0], // rock
    [160.0, 150.0, 135.0], // scree
    [100.0, 140.0, 62.0],  // grass
    [48.0, 88.0, 42.0],    // forest
    [215.0, 200.0, 155.0], // sand
    [242.0, 244.0, 250.0], // snow
    [112.0, 100.0, 80.0],  // bed
    [55.0, 42.0, 40.0],    // lava
    [92.0, 86.0, 84.0],    // ash
    [56.0, 102.0, 44.0],   // moss
    [96.0, 78.0, 62.0],    // mud
    [146.0, 140.0, 132.0], // gravel
    [156.0, 84.0, 62.0],   // redrock
];

/// Renders a 4 x 4 chunk block whose corner chunk is `(cx, cz)`.
fn tile(w: &World, cx: i32, cz: i32) -> (usize, Vec<u8>) {
    let coords: Vec<(i32, i32)> = (0..4)
        .flat_map(|j| (0..4).map(move |i| (cx + i, cz + j)))
        .collect();
    let chunks = w.chunks(&coords, oxel_landscape::default_threads());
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
                // Road bed surface and verge
                let r_surf = f64::from(c.road_masks[s][0]) / 255.0;
                let r_verge = f64::from(c.road_masks[s][1]) / 255.0;
                if r_verge > 0.0 {
                    col = lerp3(col, [115.0, 130.0, 75.0], r_verge * 0.75);
                }
                if r_surf > 0.0 {
                    col = lerp3(col, [155.0, 140.0, 115.0], r_surf * 0.95);
                }

                // Shading with lighting
                let k_light = 0.5 + 0.7 * light;
                col = col.map(|v| v * k_light);

                // Subtle contour lines (5m intermediate, 25m index)
                let h_curr = c.heights[s];
                let h_right = c.heights[s + 1];
                let h_down = c.heights[s + c.side];
                let c5_curr = (h_curr / 5.0).floor();
                let c5_r = (h_right / 5.0).floor();
                let c5_d = (h_down / 5.0).floor();
                if c5_curr != c5_r || c5_curr != c5_d {
                    let c25_curr = (h_curr / 25.0).floor();
                    let c25_r = (h_right / 25.0).floor();
                    let c25_d = (h_down / 25.0).floor();
                    if c25_curr != c25_r || c25_curr != c25_d {
                        col = col.map(|v| v * 0.70);
                    } else {
                        col = col.map(|v| v * 0.85);
                    }
                }

                if c.water[s] != WaterKind::None {
                    let depth = f64::from(c.water_level[s] - c.heights[s]);
                    let deep = match c.water[s] {
                        WaterKind::Sea => [25.0, 70.0, 120.0],
                        _ => [35.0, 90.0, 150.0],
                    };
                    col = lerp3(col, deep, 0.45 + depth / 6.0);
                }
                // Footprint rings white, blend outer rings yellow.
                let (ox, oz) = c.origin();
                let (x, z) = (ox + i as f64 * c.spacing, oz + j as f64 * c.spacing);
                for site in &w.sites {
                    let d = oxel_core::libm::hypot(x - site.centre.0, z - site.centre.1);
                    if (d - site.radius_m).abs() < 0.6 {
                        col = [250.0, 250.0, 250.0];
                    } else if (d - site.radius_m - site.blend_m).abs() < 0.6 {
                        col = [240.0, 210.0, 40.0];
                    }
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

/// The switchback to frame: of every switchback `oxel_landscape::switchbacks`
/// finds, the one with the largest climb. Prints how many there are and the
/// framed one's heading change and climb.
fn find_switchback(w: &World) -> Option<(f64, f64)> {
    let mut all = Vec::new();
    for (k, r) in w.roads.iter().enumerate() {
        for s in oxel_landscape::switchbacks(r) {
            all.push((k, s));
        }
    }
    println!("switchbacks: {} on {} roads", all.len(), {
        let mut roads: Vec<usize> = all.iter().map(|(k, _)| *k).collect();
        roads.dedup();
        roads.len()
    });
    let (k, s) = all
        .into_iter()
        .max_by(|a, b| a.1.climb_m.total_cmp(&b.1.climb_m))?;
    println!(
        "  framed switchback: road {k} point {} at ({:.0}, {:.0}), bed {:.0} m, heading change {:.0}°, climb {:.0} m within 100 m either side",
        s.point, s.at.0, s.at.1, w.roads[k].points[s.point][1], s.turn_deg, s.climb_m
    );
    Some(s.at)
}

fn previews(w: &World, out: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let len = w.nx * w.nz;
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
    // The town whose pad and blend fit the tile best (the smallest that still
    // fills it), else the first site's eastern edge. The tile draws each
    // footprint ring white and each blend's outer ring yellow.
    let framed = w
        .sites
        .iter()
        .filter(|s| s.kind == "town" && s.radius_m + s.blend_m <= 126.0)
        .max_by(|a, b| (a.radius_m + a.blend_m).total_cmp(&(b.radius_m + b.blend_m)));
    let platform = match framed {
        Some(s) => {
            println!(
                "  framed platform: {} ({}), centre ({:.0}, {:.0}), radius {:.0} m, blend {:.0} m, whole site in the tile",
                s.name, s.kind, s.centre.0, s.centre.1, s.radius_m, s.blend_m
            );
            w.cell_at(s.centre.0, s.centre.1)
        }
        None => w.sites.first().and_then(|s| {
            println!(
                "  framed platform: the eastern edge of {} ({}), radius {:.0} m, blend {:.0} m",
                s.name, s.kind, s.radius_m, s.blend_m
            );
            w.cell_at(s.centre.0 + s.radius_m, s.centre.1)
        }),
    };
    let switchback_at = find_switchback(w);
    let switchback = switchback_at.and_then(|(x, z)| w.cell_at(x, z));

    let mut tiles = Vec::new();
    for (name, cell) in [
        ("valley", valley),
        ("peak", peak),
        ("river mouth", mouth),
        ("volcano", volcano),
        ("platform", platform),
        ("switchback", switchback),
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
        let t = tile(w, cx, cz);
        if name == "platform" {
            write_png(&out.join("platform.png"), t.0, t.0, &t.1)?;
        } else if name == "switchback" {
            write_png(&out.join("switchback.png"), t.0, t.0, &t.1)?;
        }
        tiles.push(t);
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
    write_png(&out.join("chunks.png"), width, size, &img)?;
    if switchback_at.is_none() {
        return Err("no road has a switchback (oxel_landscape::switchbacks found none)".into());
    }
    Ok(())
}
