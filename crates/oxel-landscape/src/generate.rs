//! Global generation: uplift and multi-resolution erosion, the volcano, lake
//! basins, then hydrology (lakes, outlets, rivers), the sea floor, climate,
//! biomes, settlements and roads.

use std::collections::VecDeque;

use oxel_core::{Rng, libm};

use crate::flow::{self, Grid, fu, u};
use crate::noise::Noise;
use crate::par;
use crate::recipe::Recipe;
use crate::shape::{Shape, noise_seed, smoothstep, stream};
use crate::{Biome, CellKind, Lake, World, erosion};

/// Generates the global grid for `r` with up to `threads` threads, with the
/// pins that can't stand where pinned as `(name, problem)`.
pub(crate) fn generate(r: &Recipe, threads: usize) -> (World, Vec<(String, String)>) {
    let shape = Shape::new(r);
    let half_x = r.size_x() / 2.0;
    let half_z = r.size_z() / 2.0;
    let e = &r.erosion;
    let levels = e.iterations.len();
    let mut g = Grid {
        nx: r.cells_x() >> (levels - 1),
        nz: r.cells_z() >> (levels - 1),
        cell: r.cell_m * f64::from(1u32 << (levels - 1)),
        half_x,
        half_z,
    };
    let mut h = par::map(g.nx, g.nz, threads, |i| {
        let (x, z) = g.centre(i);
        if shape.land(x, z) > 0.0 {
            3.0 * (1.0 + shape.init.fbm(x / 700.0, z / 700.0, 5))
        } else {
            0.0
        }
    });
    let jitter = Noise::new(noise_seed(r.seed, stream::UPSAMPLE));
    let step = erosion::Step {
        k_dt: e.erodibility * e.time_step_yr,
        d_dt: e.diffusion_m2_per_yr * e.time_step_yr,
        fill: true,
    };
    let mut sink = Vec::new();
    let mut uplift = Vec::new();
    for (level, &iterations) in e.iterations.iter().enumerate() {
        if level > 0 {
            let fine = Grid {
                nx: g.nx * 2,
                nz: g.nz * 2,
                cell: g.cell / 2.0,
                half_x,
                half_z,
            };
            let (coarse, old) = (g, h);
            h = par::map(fine.nx, fine.nz, threads, |i| {
                let (x, z) = fine.centre(i);
                let s = 3.0 * fine.cell;
                coarse.bilinear(&old, x, z) + 0.5 * jitter.fbm(x / s, z / s, 2)
            });
            g = fine;
        }
        sink = par::map(g.nx, g.nz, threads, |i| {
            let (x, z) = g.centre(i);
            g.border(i) || shape.land(x, z) <= 0.0
        });
        uplift = par::map(g.nx, g.nz, threads, |i| {
            if sink[i] {
                return 0.0;
            }
            let (x, z) = g.centre(i);
            shape.uplift(x, z) * e.uplift_m_per_yr * e.time_step_yr
        });
        for (v, &s) in h.iter_mut().zip(&sink) {
            if s {
                *v = 0.0;
            }
        }
        erosion::stream_power(&mut h, &uplift, &sink, g, step, iterations, threads);
    }

    // Scale so the highest land outside the volcano reaches the recipe's peak.
    let away_from_volcano: Vec<bool> = (0..g.len())
        .map(|i| {
            let (x, z) = g.centre(i);
            !sink[i]
                && r.volcano
                    .as_ref()
                    .is_none_or(|v| shape.cone(v, x, z) == 0.0)
        })
        .collect();
    let rescale = |h: &mut [f64], uplift: &mut [f64]| {
        let top = h
            .iter()
            .zip(&away_from_volcano)
            .filter(|(_, a)| **a)
            .fold(0.0_f64, |m, (v, _)| m.max(*v));
        let scale = if top > 0.0 { r.peak_m / top } else { 1.0 };
        for v in h.iter_mut().chain(uplift.iter_mut()) {
            *v *= scale;
        }
    };
    rescale(&mut h, &mut uplift);

    let mut crater = vec![false; g.len()];
    if let Some(v) = &r.volcano {
        let old = h;
        h = par::map(g.nx, g.nz, threads, |i| {
            let (x, z) = g.centre(i);
            if sink[i] {
                old[i]
            } else {
                old[i] + shape.cone(v, x, z)
            }
        });
    }
    let post = erosion::Step {
        fill: false,
        ..step
    };
    erosion::stream_power(&mut h, &uplift, &sink, g, post, e.post_iterations, threads);
    if !r.regions.is_empty() {
        // Stepped mesas: a monotonic staircase keeps drainage downhill while
        // turning canyon slopes into flat-topped sandstone plateaus.
        for i in 0..g.len() {
            if sink[i] || h[i] <= 0.0 {
                continue;
            }
            let (x, z) = g.centre(i);
            let reg = shape.region(x, z);
            if reg.mesas > 0.0 && reg.mesa_step_m > 0.0 {
                let s = reg.mesa_step_m;
                let k = (h[i] / s).floor();
                let f = h[i] / s - k;
                let terraced = s * (k + smoothstep(0.18, 0.82, f));
                h[i] += (terraced - h[i]) * reg.mesas;
            }
        }
    }
    // Talus relaxation trims the peaks; rescale between rounds so the peak
    // ends close to the recipe's.
    let talus = libm::tan(e.talus_deg.to_radians());
    for round in 0..3 {
        erosion::thermal(&mut h, &sink, g, talus, e.thermal_passes / 3, threads);
        if round < 2 {
            rescale(&mut h, &mut uplift);
        }
    }
    if let Some(v) = &r.volcano {
        // Erosion has rounded the summit, so cut the crater below the mean
        // height of its rim: the bowl then holds close to its full depth.
        let ring = |x: f64, z: f64| {
            let (dx, dz) = (x - v.centre.0, z - v.centre.1);
            (dx * dx + dz * dz).sqrt() / v.crater_radius_m
        };
        // The rim's mean height: a gully notching the rim breaches the bowl
        // there rather than lowering the whole summit.
        let (sum, count) = (0..g.len())
            .filter(|&i| {
                let (x, z) = g.centre(i);
                (1.0..1.5).contains(&ring(x, z))
            })
            .fold((0.0, 0.0), |(s, c), i| (s + h[i], c + 1.0));
        let rim = sum / count;
        for i in 0..g.len() {
            let (x, z) = g.centre(i);
            let cut = shape.crater(v, x, z);
            if cut > 0.0 && !sink[i] && count > 0.0 {
                h[i] = h[i].min(rim - cut);
                crater[i] = true;
            }
        }
    }
    if !r.regions.is_empty() {
        // Macro dune ridges over arid sand deserts, faded near coasts and pinned oases.
        let old = h;
        h = par::map(g.nx, g.nz, threads, |i| {
            if sink[i] || old[i] <= 2.0 {
                return old[i];
            }
            let (x, z) = g.centre(i);
            let reg = shape.region(x, z);
            if reg.dune_relief_m <= 0.0 {
                return old[i];
            }
            let mut oasis_fade = 1.0;
            for pl in &r.lakes.pinned {
                let d = libm::hypot(x - pl.centre.0, z - pl.centre.1);
                oasis_fade *= smoothstep(pl.radius_m * 1.1, pl.radius_m * 2.2, d);
            }
            let coast_fade = smoothstep(2.0, 14.0, old[i]);
            let ridge = shape.dune_ridge(x, z, r.climate.wind_from_deg, 320.0);
            old[i] + reg.dune_relief_m * ridge * coast_fade * oasis_fade
        });
    }
    let pinned_lake = dig_basins(&mut h, &sink, &shape, g, r, threads);
    let ocean: Vec<bool> = (0..g.len())
        .map(|i| {
            let (x, z) = g.centre(i);
            shape.land(x, z) <= 0.0
        })
        .collect();
    hydrology(
        h,
        &sink,
        &ocean,
        &crater,
        &pinned_lake,
        &shape,
        g,
        r,
        threads,
    )
}

/// Digs pinned lake/oasis basins and seeded valley basins. The lakes
/// themselves fill in [`hydrology`]. Returns a mask of cells belonging to
/// pinned basins.
fn dig_basins(
    h: &mut [f64],
    sink: &[bool],
    shape: &Shape<'_>,
    g: Grid,
    r: &Recipe,
    threads: usize,
) -> Vec<bool> {
    let lk = &r.lakes;
    let mut pinned_mask = vec![false; g.len()];
    let mut placed: Vec<(f64, f64, f64)> = Vec::new();
    if !lk.pinned.is_empty() {
        let noise = Noise::new(noise_seed(r.seed, stream::LAKE_SHAPE));
        for pl in &lk.pinned {
            let (x, z) = pl.centre;
            let radius = pl.radius_m;
            let depth = pl.depth_m;
            let reach = 1.4 * radius;
            let mut rim_samples = Vec::new();
            for j in 0..g.len() {
                let (cx, cz) = g.centre(j);
                let (dx, dz) = (cx - x, cz - z);
                if sink[j] || dx.abs() > reach || dz.abs() > reach {
                    continue;
                }
                let d = libm::hypot(dx, dz) / radius;
                if (0.95..=1.2).contains(&d) {
                    rim_samples.push(h[j]);
                }
            }
            if rim_samples.is_empty() {
                continue;
            }
            rim_samples.sort_by(f64::total_cmp);
            // Lowest rim height keeps the lake inside its own basin without
            // spilling into neighbouring troughs or dune swales.
            let rim = rim_samples[0].max(2.0);
            placed.push((x, z, radius));
            for j in 0..g.len() {
                let (cx, cz) = g.centre(j);
                let (dx, dz) = (cx - x, cz - z);
                if sink[j] || dx.abs() > reach || dz.abs() > reach {
                    continue;
                }
                let s = 0.7 * radius;
                let t = (dx * dx + dz * dz).sqrt() / radius + 0.22 * noise.fbm(cx / s, cz / s, 3);
                if t < 1.0 {
                    let b = 1.0 - t * t;
                    let target = (rim - depth * b * b).max(0.5);
                    if target < h[j] {
                        h[j] = target;
                    }
                    if t < 0.85 {
                        pinned_mask[j] = true;
                    }
                }
            }
        }
    }
    if lk.count == 0 {
        return pinned_mask;
    }
    let mut f = h.to_vec();
    flow::flood(&mut f, g, sink, true);
    let rec = flow::receivers(&f, g, sink, threads);
    let order = flow::stack(&rec);
    let area = flow::accumulate(&order, &rec, &vec![g.cell * g.cell; g.len()]);
    let coast = flow::distance(g, sink);
    let noise = Noise::new(noise_seed(r.seed, stream::LAKE_SHAPE));
    let mut rng = Rng::new(r.seed).fork(stream::LAKES);
    let pinned_count = placed.len();
    let cells = u(g.len());
    let coast_pad = r.size_x().min(r.size_z()) / 20.0;
    for _ in 0..4000 {
        if placed.len() - pinned_count >= lk.count as usize {
            break;
        }
        let i = rng.below(cells) as usize;
        let radius = rng.range_f64(lk.radius_m.0, lk.radius_m.1);
        let depth = rng.range_f64(lk.depth_m.0, lk.depth_m.1);
        let (x, z) = g.centre(i);
        let ok_site = !sink[i]
            && (0.5e6..400e6).contains(&area[i])
            && h[i] > 20.0
            && h[i] < 0.6 * r.peak_m
            && coast[i] > radius + coast_pad
            && (r.regions.is_empty() || shape.region(x, z).dunes < 0.3)
            && r.plains.iter().all(|p| {
                let (dx, dz) = (x - p.centre.0, z - p.centre.1);
                (dx * dx + dz * dz).sqrt() > p.radius_m + radius
            })
            && r.volcano.as_ref().is_none_or(|v| {
                let (dx, dz) = (x - v.centre.0, z - v.centre.1);
                (dx * dx + dz * dz).sqrt() > v.radius_m + radius
            })
            && placed.iter().all(|&(px, pz, pr)| {
                let (dx, dz) = (x - px, z - pz);
                (dx * dx + dz * dz).sqrt() > 2.5 * (radius + pr)
            });
        if !ok_site {
            continue;
        }
        placed.push((x, z, radius));
        let reach = 1.4 * radius;
        for j in 0..g.len() {
            let (cx, cz) = g.centre(j);
            let (dx, dz) = (cx - x, cz - z);
            if sink[j] || dx.abs() > reach || dz.abs() > reach {
                continue;
            }
            let s = 0.7 * radius;
            let t = (dx * dx + dz * dz).sqrt() / radius + 0.25 * noise.fbm(cx / s, cz / s, 3);
            if t < 1.0 {
                let b = 1.0 - t * t;
                h[j] -= depth * b * b;
            }
        }
    }
    pinned_mask
}

/// The final drainage: fills small depressions with sediment, keeps the rest
/// as lakes with one outlet each, routes every cell, accumulates rain into
/// rivers, then adds the sea floor, climate, biomes, lava, settlements and roads.
#[expect(clippy::too_many_arguments, reason = "single internal pipeline step")]
fn hydrology(
    mut h: Vec<f64>,
    sink: &[bool],
    ocean: &[bool],
    crater: &[bool],
    pinned_lake: &[bool],
    shape: &Shape<'_>,
    g: Grid,
    r: &Recipe,
    threads: usize,
) -> (World, Vec<(String, String)>) {
    let len = g.len();
    let mut level = h.clone();
    flow::flood(&mut level, g, sink, false);

    // Depressions: 8-connected regions under their spill level.
    let mut lake = vec![0u32; len];
    let mut lakes_cells: Vec<Vec<u32>> = Vec::new();
    let mut seen = vec![false; len];
    let lava_crater = r.volcano.as_ref().is_some_and(|v| !v.crater_lake);
    let min_cells = r.lakes.min_area_m2 / (g.cell * g.cell);
    let max_cells = r.lakes.max_area_m2 / (g.cell * g.cell);
    let alluvium = Noise::new(noise_seed(r.seed, stream::ALLUVIUM));
    let mut lava_pit = vec![false; len];
    for start in 0..len {
        if seen[start] || sink[start] || level[start] <= h[start] {
            continue;
        }
        let mut cells = vec![u(start)];
        seen[start] = true;
        let mut p = 0;
        while p < cells.len() {
            let c = cells[p] as usize;
            p += 1;
            for k in 0..8 {
                if let Some(j) = g.neighbour(c, k)
                    && !seen[j]
                    && !sink[j]
                    && level[j] > h[j]
                {
                    seen[j] = true;
                    cells.push(u(j));
                }
            }
        }
        let depth = cells
            .iter()
            .map(|&c| level[c as usize] - h[c as usize])
            .fold(0.0, f64::max);
        let in_crater = cells.iter().any(|&c| crater[c as usize]);
        let is_pinned = cells.iter().any(|&c| pinned_lake[c as usize]);
        let in_dunes = !is_pinned && !r.regions.is_empty() && {
            let (x, z) = g.centre(cells[0] as usize);
            shape.region(x, z).dunes > 0.45
        };
        let keep = if is_pinned {
            depth >= 1.0 && fu(cells.len()) >= 4.0 && fu(cells.len()) <= max_cells
        } else {
            depth >= r.lakes.min_depth_m
                && fu(cells.len()) >= min_cells
                && fu(cells.len()) <= max_cells
                && !(in_crater && lava_crater)
                && !in_dunes
        };
        if in_crater && lava_crater {
            // A lava crater stays sunken: no sediment, no water. Routing
            // below still passes across it to the lowest point of its rim.
            for &c in &cells {
                lava_pit[c as usize] = true;
            }
            continue;
        }
        if keep {
            lakes_cells.push(cells);
            let id = u(lakes_cells.len());
            for &c in &lakes_cells[lakes_cells.len() - 1] {
                lake[c as usize] = id;
            }
        } else {
            // Sediment fills it as an alluvial surface: a gentle slope down
            // to where it spills, with low swells and swales on it, so it
            // keeps some relief and rivers wander across it.
            let dist = spill_distance(&cells, &h, &level, sink, g);
            for (&c, d) in cells.iter().zip(dist) {
                let (x, z) = g.centre(c as usize);
                let swell = alluvium.fbm(x / 1100.0, z / 1100.0, 3);
                let bump = alluvium.fbm(x / 350.0 + 17.0, z / 350.0, 3);
                h[c as usize] = level[c as usize]
                    + ALLUVIAL_GRADE * d
                    + 6.0 * (0.5 + 0.5 * swell).clamp(0.0, 1.0)
                    + 2.0 * (0.5 + 0.5 * bump).clamp(0.0, 1.0);
            }
        }
    }

    // Route everything else strictly downhill.
    let mut f = h.clone();
    flow::flood(&mut f, g, sink, true);
    for i in 0..len {
        if !sink[i] && lake[i] == 0 && !lava_pit[i] {
            h[i] = f[i];
        }
    }
    let mut rec = flow::receivers(&f, g, sink, threads);
    let mut lakes = Vec::with_capacity(lakes_cells.len());
    let mut reached = vec![false; len];
    for (k, cells) in lakes_cells.iter().enumerate() {
        let id = u(k + 1);
        let mut c = cells[0] as usize;
        while lake[c] == id {
            c = rec[c] as usize;
        }
        let outlet = c;
        // Every lake cell drains to the one outlet, breadth-first.
        let mut queue = VecDeque::from([outlet]);
        while let Some(p) = queue.pop_front() {
            for k in 0..8 {
                if let Some(j) = g.neighbour(p, k)
                    && lake[j] == id
                    && !reached[j]
                {
                    reached[j] = true;
                    rec[j] = u(p);
                    queue.push_back(j);
                }
            }
        }
        lakes.push(Lake {
            level: (h[outlet] + r.sea_level_m) as f32,
            outlet: u(outlet),
            cells: u(cells.len()),
        });
    }

    let dry: Vec<f64> = h.iter().map(|&v| v.max(0.0)).collect();
    let rain = rain(&dry, ocean, g, r, threads);
    let order = flow::stack(&rec);
    let cell_km2 = g.cell * g.cell / 1e6;
    let weight: Vec<f64> = rain.iter().map(|&w| w * cell_km2).collect();
    let flow_km2 = flow::accumulate(&order, &rec, &weight);

    let rv = &r.rivers;
    let mut river_width = vec![0.0f32; len];
    let mut river_depth = vec![0.0f32; len];
    for i in 0..len {
        // No river runs on the lava crater's floor (rain soaks into it).
        if !ocean[i] && lake[i] == 0 && !lava_pit[i] && flow_km2[i] >= rv.min_catchment_km2 {
            let w = (rv.width_m_per_sqrt_km2 * flow_km2[i].sqrt())
                .clamp(rv.min_width_m, rv.max_width_m);
            river_width[i] = w as f32;
            river_depth[i] = (0.3 + w * rv.depth_per_width) as f32;
        }
    }

    // Sea floor: a shelf, then deeper water.
    let land: Vec<bool> = ocean.iter().map(|&o| !o).collect();
    let from_land = flow::distance(g, &land);
    let c = &r.coast;
    for i in 0..len {
        if ocean[i] {
            let d = from_land[i];
            h[i] = -(1.0
                + c.shelf_depth_m * smoothstep(0.0, c.shelf_width_m, d)
                + 3.0 * c.shelf_depth_m * smoothstep(c.shelf_width_m, 4.0 * c.shelf_width_m, d));
        }
    }

    let kind: Vec<CellKind> = (0..len)
        .map(|i| {
            if ocean[i] {
                CellKind::Ocean
            } else if lake[i] != 0 {
                CellKind::Lake
            } else {
                CellKind::Land
            }
        })
        .collect();
    let lava = lava(&rec, &kind, crater, g, r);
    let ash = ash(r, g, &kind);
    let water: Vec<bool> = (0..len)
        .map(|i| kind[i] != CellKind::Land || river_width[i] > 0.0)
        .collect();
    let to_water = flow::distance(g, &water);
    let to_ocean = flow::distance(g, ocean);
    let slope = slope(&h, g, threads);
    let cl = &r.climate;
    let z_span = r.size_z();
    let has_regions = !r.regions.is_empty();
    let mut temperature = vec![0.0f32; len];
    let mut moisture = vec![0.0f32; len];
    let mut biome = vec![Biome::Ocean; len];
    for i in 0..len {
        let (x, z) = g.centre(i);
        let mut t = cl.sea_level_temp_c - cl.lapse_c_per_km * h[i].max(0.0) / 1000.0
            + cl.north_south_c * z / z_span;
        let mut m = (0.55 * rain[i] + 0.45 * libm::exp(-to_water[i] / 1200.0)).clamp(0.0, 1.0);
        let reg = if has_regions {
            let reg = shape.region(x, z);
            t += reg.temp_c;
            m = (m + reg.moisture).clamp(0.0, 1.0);
            reg
        } else {
            crate::shape::RegionSample::default()
        };
        temperature[i] = t as f32;
        moisture[i] = m as f32;
        biome[i] = match kind[i] {
            CellKind::Ocean => Biome::Ocean,
            CellKind::Lake => Biome::Lake,
            CellKind::Land => {
                let s = slope[i];
                if lava[i] > 0.5 || ash[i] > 0.5 {
                    Biome::Volcanic
                } else if h[i] < 3.0 && to_ocean[i] < 150.0 {
                    Biome::Beach
                } else if t < cl.snow_temp_c {
                    Biome::Snow
                } else if has_regions && reg.dunes > 0.45 && m < 0.45 {
                    Biome::Desert
                } else if has_regions && reg.mesas > 0.45 {
                    Biome::Badlands
                } else if t < cl.snow_temp_c + 3.5 || s > 1.0 {
                    Biome::Alpine
                } else if m > 0.85 && s < 0.04 {
                    Biome::Wetland
                } else if m < 0.3 {
                    Biome::Steppe
                } else if (m > 0.5 && t < 24.0 && s < 0.8)
                    || (has_regions && reg.lush > 0.4 && m > 0.45 && s < 0.8)
                {
                    Biome::Forest
                } else {
                    Biome::Grassland
                }
            }
        };
    }

    // Heights in world coordinates, as stored; sites are placed only where
    // the road router (which reads the stored grid) can reach them.
    let mut height: Vec<f32> = h.iter().map(|&v| (v + r.sea_level_m) as f32).collect();
    crate::settlement::cut_terraces(r, g, &mut height, &water);
    let routing = crate::road::Routing::new(g, &height, &kind, &river_width, &r.roads, threads);
    let (sites, bad_pins) = crate::settlement::place_sites(r, g, &routing, &to_ocean, &to_water);

    let w = World {
        recipe: r.clone(),
        nx: g.nx,
        nz: g.nz,
        cell: g.cell,
        half_x: g.half_x,
        half_z: g.half_z,
        height,
        kind,
        lake,
        lakes,
        receiver: rec,
        flow_km2: flow_km2.iter().map(|&v| v as f32).collect(),
        river_width,
        river_depth,
        temperature,
        moisture,
        biome,
        lava: lava.iter().map(|&v| v as f32).collect(),
        sites,
        roads: Vec::new(),
        bridges: Vec::new(),
        derived: crate::surface::Derived::default(),
    };
    (w, bad_pins)
}

/// Ash cover per cell, 0 to 1: the volcano's upper flanks and volcanic regions,
/// suppressed by lush oasis regions, dry land only.
pub(crate) fn ash(r: &Recipe, g: Grid, kind: &[CellKind]) -> Vec<f32> {
    if r.volcano.is_none() && r.regions.is_empty() {
        return vec![0.0; g.len()];
    }
    let shape = Shape::new(r);
    let has_regions = !r.regions.is_empty();
    (0..g.len())
        .map(|i| {
            if kind[i] != CellKind::Land {
                return 0.0;
            }
            let (x, z) = g.centre(i);
            let mut a = r.volcano.as_ref().map_or(0.0, |v| shape.ash(v, x, z));
            if has_regions {
                let reg = shape.region(x, z);
                a = a.max(reg.volcanic) * (1.0 - reg.lush);
            }
            a as f32
        })
        .collect()
}

/// Fall of a filled basin's surface toward its spill point (5 m per km).
const ALLUVIAL_GRADE: f64 = 0.005;

/// Distance in metres from each cell of a depression to its spill: the
/// depression cells beside lower or level ground outside it (or a sink).
/// Dijkstra over the depression's cells, in `cells` order.
fn spill_distance(cells: &[u32], h: &[f64], level: &[f64], sink: &[bool], g: Grid) -> Vec<f64> {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;
    // Region membership by position in `cells`, via a sorted copy.
    let mut sorted: Vec<(u32, u32)> = cells.iter().enumerate().map(|(k, &c)| (c, u(k))).collect();
    sorted.sort_unstable();
    let find = |c: usize| {
        sorted
            .binary_search_by_key(&u(c), |&(cell, _)| cell)
            .ok()
            .map(|p| sorted[p].1 as usize)
    };
    let mut dist = vec![f64::MAX; cells.len()];
    let mut heap = BinaryHeap::new();
    for (k, &c) in cells.iter().enumerate() {
        let c = c as usize;
        let spills = (0..8).any(|d| {
            g.neighbour(c, d)
                .is_some_and(|j| find(j).is_none() && (sink[j] || h[j] <= level[c]))
        });
        if spills {
            dist[k] = 0.0;
            heap.push(Reverse((0u64, u(k))));
        }
    }
    while let Some(Reverse((bits, k))) = heap.pop() {
        let k = k as usize;
        let dk = f64::from_bits(bits);
        if dk > dist[k] {
            continue;
        }
        let c = cells[k] as usize;
        for d in 0..8 {
            if let Some(j) = g.neighbour(c, d)
                && let Some(m) = find(j)
            {
                let nd = dk + g.step(c, j);
                if nd < dist[m] {
                    dist[m] = nd;
                    heap.push(Reverse((nd.to_bits(), u(m))));
                }
            }
        }
    }
    // A basin with no spill found (it cannot happen after a flood) stays flat.
    dist.iter()
        .map(|&d| if d == f64::MAX { 0.0 } else { d })
        .collect()
}

/// Slope magnitude (rise over run) from central differences.
pub(crate) fn slope(h: &[f64], g: Grid, threads: usize) -> Vec<f64> {
    let (nx, nz) = (g.nx, g.nz);
    par::map(nx, nz, threads, |i| {
        let (r, c) = (i / nx, i % nx);
        let at = |r: usize, c: usize| h[r * nx + c];
        let (c0, c1) = (c.saturating_sub(1), (c + 1).min(nx - 1));
        let (r0, r1) = (r.saturating_sub(1), (r + 1).min(nz - 1));
        let dx = (at(r, c1) - at(r, c0)) / (fu(c1 - c0) * g.cell);
        let dz = (at(r1, c) - at(r0, c)) / (fu(r1 - r0) * g.cell);
        (dx * dx + dz * dz).sqrt()
    })
}

/// Rain from the prevailing wind: more on windward slopes, less in the
/// shadow of higher ground upwind. 1.0 is a plain's rain.
fn rain(h: &[f64], ocean: &[bool], g: Grid, r: &Recipe, threads: usize) -> Vec<f64> {
    let cl = &r.climate;
    let a = cl.wind_from_deg.to_radians();
    // Unit vector toward where the wind comes from (north is -Z).
    let (ux, uz) = (libm::sin(a), -libm::cos(a));
    let step = 4.0 * g.cell;
    let steps = (6000.0 / step).ceil().max(1.0) as u32;
    par::map(g.nx, g.nz, threads, |i| {
        if ocean[i] {
            return 1.0;
        }
        let (x, z) = g.centre(i);
        let mut top = h[i];
        for k in 1..=steps {
            let d = f64::from(k) * step;
            top = top.max(g.bilinear(h, x + ux * d, z + uz * d));
        }
        let near = g.bilinear(h, x + ux * 400.0, z + uz * 400.0);
        let shadow = ((top - h[i]) / 800.0).clamp(0.0, 1.0);
        let boost = ((h[i] - near) / 300.0).clamp(0.0, 1.0);
        (0.75 + 0.5 * boost - cl.rain_shadow * shadow).clamp(0.1, 1.5)
    })
}

/// Lava: the crater floor (unless it holds a lake) and flows traced
/// downhill from seeded points on the rim, widening as they go.
fn lava(rec: &[u32], kind: &[CellKind], crater: &[bool], g: Grid, r: &Recipe) -> Vec<f64> {
    let mut m = vec![0.0; g.len()];
    let Some(v) = &r.volcano else { return m };
    if !v.crater_lake {
        for (i, &c) in crater.iter().enumerate() {
            if c {
                m[i] = 1.0;
            }
        }
    }
    let mut rng = Rng::new(r.seed).fork(stream::LAVA);
    let nx = i64::from(u(g.nx));
    let nz = i64::from(u(g.nz));
    for _ in 0..v.lava_flows {
        let a = rng.range_f64(0.0, 360.0).to_radians();
        let length = v.lava_length_m * rng.range_f64(0.5, 1.0);
        let sx = v.centre.0 + 1.2 * v.crater_radius_m * libm::sin(a);
        let sz = v.centre.1 - 1.2 * v.crater_radius_m * libm::cos(a);
        let col = ((sx + g.half_x) / g.cell).floor() as i64;
        let row = ((sz + g.half_z) / g.cell).floor() as i64;
        if !(0..nx).contains(&col) || !(0..nz).contains(&row) {
            continue;
        }
        let mut c = usize::try_from(row * nx + col).expect("inside the grid");
        let mut run = 0.0;
        loop {
            let w = v.lava_width_m * (0.7 + 1.3 * run / length);
            stamp(&mut m, g, c, w);
            let next = rec[c] as usize;
            if next == c || kind[next] != CellKind::Land || run > length {
                break;
            }
            run += g.step(c, next);
            c = next;
        }
    }
    // Two box blurs soften the edges.
    for _ in 0..2 {
        let old = m.clone();
        for i in 0..g.len() {
            let mut sum = old[i];
            let mut cnt = 1.0;
            for k in 0..8 {
                if let Some(j) = g.neighbour(i, k) {
                    sum += old[j];
                    cnt += 1.0;
                }
            }
            m[i] = sum / cnt;
        }
    }
    m
}

fn stamp(m: &mut [f64], g: Grid, c: usize, w: f64) {
    let (cx, cz) = g.centre(c);
    let reach = (w / g.cell).ceil() as isize + 1;
    let (row, col) = ((c / g.nx) as isize, (c % g.nx) as isize);
    for dr in -reach..=reach {
        for dc in -reach..=reach {
            let (Some(r), Some(cc)) = (row.checked_add(dr), col.checked_add(dc)) else {
                continue;
            };
            let (Ok(r), Ok(cc)) = (usize::try_from(r), usize::try_from(cc)) else {
                continue;
            };
            if r >= g.nz || cc >= g.nx {
                continue;
            }
            let j = r * g.nx + cc;
            let (x, z) = g.centre(j);
            let d = ((x - cx) * (x - cx) + (z - cz) * (z - cz)).sqrt();
            m[j] = f64::max(m[j], smoothstep(w, 0.6 * w, d));
        }
    }
}
