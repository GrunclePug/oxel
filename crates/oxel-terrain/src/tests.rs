//! Determinism, seam, drainage and cache tests on the small test world.

use std::sync::OnceLock;

use crate::{CellKind, Chunk, Recipe, TerrainError, WaterKind, World};

const SMALL: &str = include_str!("../recipes/small.ron");
const ISLE: &str = include_str!("../recipes/isle.ron");

fn small() -> &'static World {
    static W: OnceLock<World> = OnceLock::new();
    W.get_or_init(|| World::generate(&Recipe::parse(SMALL).expect("small recipe parses"), 4))
}

/// Surface patches hashed by the determinism test: centre, west coast, range,
/// volcano, plain, and open sea in the south-west corner.
const HASHED: [(i32, i32); 6] = [(0, 0), (-25, 4), (-3, -14), (11, 11), (-8, 9), (-31, 30)];

fn combined(w: &World, threads: usize) -> u64 {
    let mut h = crate::chunk::Fnv::new();
    h.bytes(&w.hash().to_le_bytes());
    for c in w.chunks(&HASHED, threads) {
        h.bytes(&c.hash().to_le_bytes());
    }
    h.0
}

/// Pinned hash of the small world's global grid and six chunks. Changes
/// only when generation or grid encoding changes on purpose (bump GENERATOR_VERSION too).
const PINNED: u64 = 0xc0b3_0ec7_615d_9712;

#[test]
fn output_is_identical_across_runs_and_thread_counts() {
    let recipe = Recipe::parse(SMALL).expect("parses");
    let one = World::generate(&recipe, 1);
    let three = World::generate(&recipe, 3);
    let a = combined(&one, 1);
    let b = combined(&three, 3);
    let c = combined(small(), 4);
    assert_eq!(a, b, "1 and 3 threads differ");
    assert_eq!(a, c, "two runs differ");
    assert_eq!(a, PINNED, "generation changed: got {a:#018x}");
}

#[test]
fn patches_sample_like_chunks() {
    let w = small();
    let c = w.chunk(-12, 3);
    let (x0, z0) = c.origin();
    // Same spacing over the same block: identical in every field.
    let same = w.patch(x0, z0, c.spacing, c.side);
    assert_eq!(same.hash(), c.hash(), "patch at chunk spacing differs");
    // Double spacing, offset by one fine sample: heights, masks and water
    // equal the chunk's samples at the shared positions.
    let side = (c.side - 1) / 2;
    let p = w.patch(x0 + c.spacing, z0 + c.spacing, 2.0 * c.spacing, side);
    for j in 0..side {
        for i in 0..side {
            let a = j * side + i;
            let b = (2 * j + 1) * c.side + 2 * i + 1;
            assert_eq!(p.heights[a].to_bits(), c.heights[b].to_bits());
            assert_eq!(p.water[a], c.water[b]);
            assert_eq!(p.road_masks[a], c.road_masks[b]);
        }
    }
}

fn edge_eq(a: &Chunk, ia: usize, b: &Chunk, ib: usize) -> bool {
    a.heights[ia].to_bits() == b.heights[ib].to_bits()
        && a.normals[ia] == b.normals[ib]
        && a.masks[ia] == b.masks[ib]
        && a.water[ia] == b.water[ib]
        && a.water_level[ia].to_bits() == b.water_level[ib].to_bits()
        && a.road_masks[ia] == b.road_masks[ib]
}

#[test]
fn neighbouring_chunks_share_their_edges() {
    let w = small();
    // A 4x4 block over the coast, a river and the plain; one on the volcano;
    // and one over the roads between Haven and its villages.
    let mut road_edges = 0;
    for (bx, bz) in [(-12, 2), (9, 9), (-11, 5)] {
        let coords: Vec<(i32, i32)> = (0..4)
            .flat_map(|j| (0..4).map(move |i| (bx + i, bz + j)))
            .collect();
        let chunks = w.chunks(&coords, 4);
        let at = |i: i32, j: i32| &chunks[usize::try_from(j * 4 + i).expect("in block")];
        let side = chunks[0].side;
        let mut checked = 0;
        for j in 0..4 {
            for i in 0..4 {
                let c = at(i, j);
                if i + 1 < 4 {
                    let e = at(i + 1, j);
                    for k in 0..side {
                        road_edges += usize::from(c.road_masks[k * side + side - 1] != [0, 0]);
                        assert!(
                            edge_eq(c, k * side + side - 1, e, k * side),
                            "x edge of {:?} row {k}",
                            (c.cx, c.cz)
                        );
                        checked += 1;
                    }
                }
                if j + 1 < 4 {
                    let s = at(i, j + 1);
                    for k in 0..side {
                        road_edges += usize::from(c.road_masks[(side - 1) * side + k] != [0, 0]);
                        assert!(
                            edge_eq(c, (side - 1) * side + k, s, k),
                            "z edge of {:?} col {k}",
                            (c.cx, c.cz)
                        );
                        checked += 1;
                    }
                }
            }
        }
        assert_eq!(checked, 24 * side);
        // The edge test must see real relief, not a flat sea.
        let (lo, hi) = chunks
            .iter()
            .flat_map(|c| c.heights.iter())
            .fold((f32::MAX, f32::MIN), |(lo, hi), &h| (lo.min(h), hi.max(h)));
        assert!(hi - lo > 5.0, "block {bx},{bz} spans {lo}..{hi}");
    }
    // Some compared edges cross a road bed or verge.
    assert!(road_edges > 0, "no road crosses a compared edge");
}

#[test]
fn edge_test_catches_a_seam() {
    // A chunk compared with a shifted copy of itself must fail edge_eq.
    let w = small();
    let a = w.chunk(0, 0);
    let b = w.chunk(1, 0);
    let side = a.side;
    assert!(edge_eq(&a, side - 1, &b, 0));
    assert!(!edge_eq(&a, side - 2, &b, 0), "neighbouring samples differ");
}

#[test]
fn rivers_run_downhill_to_lakes_the_sea_or_the_edge() {
    let ends = walk_rivers(small());
    assert!(ends[0] > 0, "some rivers reach the sea: {ends:?}");
}

#[test]
fn rivers_skirt_a_lava_crater() {
    let text = SMALL.replace("crater_lake: true", "crater_lake: false");
    assert_ne!(text, SMALL, "the small recipe has a crater lake to swap");
    let w = World::generate(&Recipe::parse(&text).expect("parses"), 4);
    let v = w.recipe.volcano.clone().expect("has a volcano");
    let cell_xz = |i: usize| {
        (
            -w.half_x + (fu(i % w.nx) + 0.5) * w.cell,
            -w.half_z + (fu(i / w.nx) + 0.5) * w.cell,
        )
    };
    let in_crater = |i: usize| {
        let (x, z) = cell_xz(i);
        let (dx, dz) = (x - v.centre.0, z - v.centre.1);
        dx * dx + dz * dz < v.crater_radius_m * v.crater_radius_m
    };
    let crater: Vec<usize> = (0..w.nx * w.nz).filter(|&i| in_crater(i)).collect();
    assert!(!crater.is_empty(), "the crater covers cells");
    for &i in &crater {
        assert_eq!(
            w.kind[i],
            CellKind::Land,
            "a lava crater holds no water ({i})"
        );
        assert!(
            w.river_width[i] == 0.0,
            "a river runs through the lava crater ({i})"
        );
    }
    let ends = walk_rivers(&w);
    assert!(ends[0] > 0, "some rivers reach the sea: {ends:?}");
}

fn fu(v: usize) -> f64 {
    f64::from(u32::try_from(v).expect("small index"))
}

/// Walks the receiver chain from every river cell, asserting each step is
/// downhill or level along a river and ends in the sea, a lake or the map
/// edge. Returns how many walks ended in the sea, a lake and a self-sink.
fn walk_rivers(w: &World) -> [usize; 3] {
    let len = w.nx * w.nz;
    let rivers: Vec<usize> = (0..len)
        .filter(|&i| w.kind[i] == CellKind::Land && w.river_width[i] > 0.0)
        .collect();
    assert!(rivers.len() > 50, "only {} river cells", rivers.len());
    let mut ends = [0usize; 3];
    for &start in &rivers {
        let mut c = start;
        for steps in 0.. {
            assert!(steps <= len, "cycle from {start}");
            let r = w.receiver[c] as usize;
            if r == c {
                assert!(
                    w.kind[c] == CellKind::Ocean
                        || c / w.nx == 0
                        || c % w.nx == 0
                        || c / w.nx == w.nz - 1
                        || c % w.nx == w.nx - 1,
                    "river from {start} ends at {c} inland"
                );
                ends[2] += 1;
                break;
            }
            match w.kind[r] {
                CellKind::Ocean => {
                    ends[0] += 1;
                    break;
                }
                CellKind::Lake => {
                    ends[1] += 1;
                    break;
                }
                CellKind::Land => {
                    assert!(
                        w.height[r] <= w.height[c],
                        "uphill {c} ({}) -> {r} ({})",
                        w.height[c],
                        w.height[r]
                    );
                    assert!(w.river_width[r] > 0.0, "a river continues as a river");
                    c = r;
                }
            }
        }
    }
    ends
}

#[test]
fn every_lake_has_one_outlet_at_its_level() {
    let w = small();
    assert!(!w.lakes.is_empty(), "the small world has lakes");
    for (k, lake) in w.lakes.iter().enumerate() {
        let id = u32::try_from(k + 1).expect("few lakes");
        let outlet = lake.outlet as usize;
        assert_ne!(
            w.kind[outlet],
            CellKind::Lake,
            "the outlet is outside the lake"
        );
        assert_eq!(w.height[outlet], lake.level, "lake {k} spills at its level");
        let cells: Vec<usize> = (0..w.nx * w.nz).filter(|&i| w.lake[i] == id).collect();
        assert_eq!(cells.len(), lake.cells as usize);
        for &start in &cells {
            assert!(w.height[start] <= lake.level, "lake bed below the surface");
            let mut c = start;
            while w.lake[c] == id {
                c = w.receiver[c] as usize;
            }
            assert_eq!(
                c, outlet,
                "lake {k} cell {start} leaves by {c}, not the outlet"
            );
        }
    }
}

/// A chunk of the small world with lake water in it, and the sea corner.
fn wet_chunks(w: &World) -> [(i32, i32); 2] {
    let cell = (0..w.lake.len()).find(|&i| w.lake[i] > 0).expect("a lake");
    let (x, z) = w.cell_centre(cell);
    let at = |v: f64| {
        let c = (v / oxel_core::scene::EDGE).floor();
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a chunk index of a 4 km world"
        )]
        let c = c as i32;
        c
    };
    [(at(x), at(z)), (-31, 30)]
}

#[test]
fn streamed_chunks_are_the_same_whatever_order_they_load_in() {
    use oxel_core::{ChunkCoord, ChunkSource};
    let w = std::sync::Arc::new(small().clone());
    let [lake, sea] = wet_chunks(&w);
    let coords: Vec<ChunkCoord> = [lake, sea, (0, 0), (11, 11), (lake.0 + 1, lake.1)]
        .iter()
        .map(|&(x, z)| oxel_core::scene::address(x, 0, z))
        .collect();
    let mut forward = crate::TerrainSource::new(std::sync::Arc::clone(&w));
    let mut backward = crate::TerrainSource::new(std::sync::Arc::clone(&w));
    let a: Vec<_> = coords
        .iter()
        .map(|&c| forward.load(c).expect("loads"))
        .collect();
    let mut b: Vec<_> = coords
        .iter()
        .rev()
        .map(|&c| backward.load(c).expect("loads"))
        .collect();
    b.reverse();
    assert!(a == b, "chunks differ by load order");
    for (c, t) in coords.iter().zip(&a) {
        let [x, _, z] = oxel_core::scene::indices(*c).expect("column");
        assert_eq!(*t, crate::TerrainChunk::build(&w, x, z));
    }
    // Generated lazily from a recipe on the loader thread: the same chunks.
    let mut lazy =
        crate::TerrainSource::from_recipe(Recipe::parse(SMALL).expect("parses"), None, 2);
    assert!(lazy.load(coords[0]).expect("loads") == a[0]);
    // Terrain chunks are columns.
    assert!(forward.load(oxel_core::scene::address(0, 1, 0)).is_err());
}

#[test]
fn pools_cover_exactly_the_lake_and_sea_samples() {
    let w = small();
    let mut kinds = [0usize; 2];
    for (cx, cz) in wet_chunks(w).into_iter().chain(HASHED) {
        let t = crate::TerrainChunk::build(w, cx, cz);
        let c = &t.chunk;
        let (x0, z0) = c.origin();
        for row in 0..c.side {
            for col in 0..c.side {
                let i = row * c.side + col;
                let p = oxel_core::glam::DVec2::new(
                    x0 + crate::flow::fu(col) * c.spacing,
                    z0 + crate::flow::fu(row) * c.spacing,
                );
                let over: Vec<f64> = t
                    .pools
                    .iter()
                    .filter(|pool| pool.area.contains(p))
                    .map(|pool| pool.surface)
                    .collect();
                match c.water[i] {
                    WaterKind::Sea | WaterKind::Lake => {
                        kinds[usize::from(c.water[i] == WaterKind::Lake)] += 1;
                        assert_eq!(
                            over,
                            [f64::from(c.water_level[i])],
                            "chunk ({cx}, {cz}) sample {i}"
                        );
                    }
                    _ => assert!(
                        over.is_empty(),
                        "chunk ({cx}, {cz}) sample {i} is dry: {over:?}"
                    ),
                }
            }
        }
        // Merged: far fewer pools than wet samples.
        let wet = c
            .water
            .iter()
            .filter(|k| matches!(k, WaterKind::Sea | WaterKind::Lake))
            .count();
        assert!(
            t.pools.len() * 4 <= wet.max(4),
            "{} pools for {wet} samples",
            t.pools.len()
        );
    }
    assert!(
        kinds[0] > 0 && kinds[1] > 0,
        "sea and lake samples seen: {kinds:?}"
    );
}

#[test]
fn the_required_set_is_the_block_around_each_character() {
    use oxel_core::ChunkCoord;
    use oxel_core::glam::DVec3;
    let one = crate::required_around(&[DVec3::new(10.0, 300.0, -10.0)], 1);
    // Ascending chunk order: by x, then z.
    let want: Vec<ChunkCoord> = [-1, 0, 1]
        .iter()
        .flat_map(|&x| [-2, -1, 0].map(|z| oxel_core::scene::address(x, 0, z)))
        .collect();
    assert_eq!(one, want);
    // Two characters a chunk apart share six; the order they come in doesn't matter.
    let (p, q) = (DVec3::new(10.0, 0.0, -10.0), DVec3::new(70.0, -50.0, -10.0));
    let two = crate::required_around(&[p, q], 1);
    assert_eq!(two.len(), 12);
    assert_eq!(two, crate::required_around(&[q, p, q], 1));
    assert!(two.windows(2).all(|w| w[0] < w[1]));
    assert_eq!(crate::required_around(&[DVec3::splat(f64::NAN)], 1), []);
}

#[test]
fn water_over_resident_chunks_does_not_depend_on_their_order() {
    use oxel_core::{ChunkCoord, Chunks};
    let w = std::sync::Arc::new(small().clone());
    let [lake, _] = wet_chunks(&w);
    let coords: Vec<ChunkCoord> = (-1..=1)
        .flat_map(|dz| {
            (-1..=1).map(move |dx| oxel_core::scene::address(lake.0 + dx, 0, lake.1 + dz))
        })
        .collect();
    let mut chunks =
        Chunks::new(crate::TerrainSource::new(std::sync::Arc::clone(&w))).expect("loader");
    let mut reversed = coords.clone();
    reversed.reverse();
    chunks.require(&reversed).expect("loads");
    let view = chunks.view();
    let a = crate::stream::water(&view, &coords);
    let b = crate::stream::water(&view, &reversed);
    assert_eq!(a, b);
    assert!(!a.bodies.is_empty());
    // Each river course once, though several chunks can list it.
    let listed: usize = coords
        .iter()
        .filter_map(|&c| view.get(c))
        .map(|t| t.rivers.len())
        .sum();
    let rivers = a
        .bodies
        .iter()
        .filter(|b| matches!(b, oxel_water::WaterBody::River(_)))
        .count();
    assert!(rivers <= listed);
    // A chunk not resident adds nothing.
    let far = [oxel_core::scene::address(lake.0 + 9, 0, lake.1)];
    assert!(crate::stream::water(&view, &far).bodies.is_empty());
}

#[test]
fn a_course_crossing_two_columns_keeps_its_id_and_ribbon() {
    use oxel_core::{ChunkCoord, Chunks};
    use oxel_core::glam::DVec2;
    use oxel_water::WaterBody;
    let w = std::sync::Arc::new(small().clone());
    let half = DVec2::new(w.half_x, w.half_z);
    let (id, river, coords) = w
        .river_courses_in(-half, half)
        .into_iter()
        .find_map(|(id, river)| {
            let mut coords: Vec<_> = river
                .sections()
                .iter()
                .filter_map(|s| oxel_core::scene::containing(s.center))
                .map(ChunkCoord::surface)
                .collect();
            coords.sort_unstable();
            coords.dedup();
            (coords.len() >= 2).then_some((id, river, coords))
        })
        .expect("a river crossing chunk boundaries");
    let mut chunks = Chunks::new(crate::TerrainSource::new(w)).unwrap();
    let reverse: Vec<_> = coords.iter().rev().copied().collect();
    chunks.require(&reverse).unwrap();
    let view = chunks.view();
    for coord in &coords {
        let (_, from_chunk) = view
            .get(*coord)
            .unwrap()
            .rivers
            .iter()
            .find(|(key, _)| *key == id)
            .expect("course across the boundary");
        assert!(from_chunk.shares_course(&river));
    }
    let water = crate::stream::water(&view, &coords);
    assert_eq!(
        water
            .bodies
            .iter()
            .filter(|b| matches!(b, WaterBody::River(r) if r.shares_course(&river)))
            .count(),
        1
    );
    assert_eq!(water, crate::stream::water(&view, &reverse));
}

#[test]
fn water_and_masks_are_consistent() {
    let w = small();
    let mut seen = [false; 4];
    for (cx, cz) in HASHED {
        let c = w.chunk(cx, cz);
        for i in 0..c.heights.len() {
            let sum: u32 = c.masks[i].iter().map(|&m| u32::from(m)).sum();
            assert_eq!(sum, 255);
            let n = c.normals[i];
            let len = n[0] * n[0] + n[1] * n[1] + n[2] * n[2];
            assert!((len - 1.0).abs() < 1e-4 && n[1] > 0.0);
            seen[c.water[i] as usize] = true;
            if c.water[i] != WaterKind::None {
                assert!(
                    c.water_level[i] > c.heights[i],
                    "water lies above the ground"
                );
            }
        }
    }
    assert!(
        seen[0] && seen[1],
        "dry ground and sea among the hashed chunks: {seen:?}"
    );
}

#[test]
fn the_cache_round_trips_and_is_keyed_by_recipe() {
    let dir = tempfile::tempdir().expect("temp dir");
    let recipe = Recipe::parse(SMALL).expect("parses");
    let (built, cached) = World::load_or_generate(&recipe, dir.path(), 2).expect("generates");
    assert!(!cached);
    let (loaded, cached) = World::load_or_generate(&recipe, dir.path(), 2).expect("loads");
    assert!(cached);
    assert_eq!(built.hash(), loaded.hash());
    assert_eq!(built.chunk(3, -4), loaded.chunk(3, -4));
    assert_eq!(built.sites, loaded.sites);
    assert_eq!(built.roads, loaded.roads);
    assert_eq!(built.bridges, loaded.bridges);
    let mut other = recipe.clone();
    other.seed += 1;
    assert_ne!(crate::cache::key(&recipe), crate::cache::key(&other));
    let path = dir.path().join("bad.bin");
    std::fs::write(&path, b"OXTERRA\0junk").expect("write");
    assert!(matches!(
        crate::cache::load(&path, &recipe, 1),
        Err(TerrainError::BadCache(_))
    ));
}

#[test]
fn concurrent_writers_all_succeed_and_leave_valid_cache() {
    let dir = tempfile::tempdir().expect("temp dir");
    let cache_path = dir.path().join("concurrent.bin");
    let w = small();
    let thread_count = 8;
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(thread_count));
    let mut handles = Vec::with_capacity(thread_count);
    for _ in 0..thread_count {
        let b = std::sync::Arc::clone(&barrier);
        let path = cache_path.clone();
        handles.push(std::thread::spawn(move || {
            b.wait();
            crate::cache::save(w, &path)
        }));
    }
    for h in handles {
        let res = h.join().expect("thread join");
        assert!(res.is_ok(), "concurrent save failed: {res:?}");
    }
    let loaded = crate::cache::load(&cache_path, &w.recipe, 1).expect("loads");
    assert_eq!(w.hash(), loaded.hash());
    for entry in std::fs::read_dir(dir.path()).expect("read_dir") {
        let entry = entry.expect("entry");
        let name = entry.file_name();
        let s = name.to_str().unwrap_or("");
        assert!(!s.ends_with(".tmp"), "temporary file left behind: {s}");
    }
}

#[test]
fn temporary_names_are_unique_contain_pid_and_share_directory() {
    let dir = tempfile::tempdir().expect("temp dir");
    let cache_path = dir.path().join("world.bin");
    let a = crate::cache::temp_path(&cache_path);
    let b = crate::cache::temp_path(&cache_path);
    assert_ne!(a, b, "temporary names must differ");
    let pid = std::process::id().to_string();
    let a_name = a.file_name().and_then(|s| s.to_str()).expect("a name");
    let b_name = b.file_name().and_then(|s| s.to_str()).expect("b name");
    assert!(
        a_name.contains(&pid),
        "temporary name {a_name} does not contain PID {pid}"
    );
    assert!(
        b_name.contains(&pid),
        "temporary name {b_name} does not contain PID {pid}"
    );
    assert_eq!(
        a.parent(),
        cache_path.parent(),
        "temporary path a not in cache directory"
    );
    assert_eq!(
        b.parent(),
        cache_path.parent(),
        "temporary path b not in cache directory"
    );
}

#[test]
fn save_failure_returns_io_and_cleans_up_temporary_file() {
    let dir = tempfile::tempdir().expect("temp dir");

    // Rename fails because target is a directory:
    let cache_path = dir.path().join("directory_target");
    std::fs::create_dir(&cache_path).expect("create target directory");
    let result = crate::cache::save(small(), &cache_path);
    assert!(
        matches!(result, Err(TerrainError::Io { .. })),
        "expected TerrainError::Io, got {result:?}"
    );

    // Write fails because parent directory does not exist:
    let missing = dir.path().join("missing_dir").join("world.bin");
    let missing_result = crate::cache::save(small(), &missing);
    assert!(
        matches!(missing_result, Err(TerrainError::Io { .. })),
        "expected TerrainError::Io, got {missing_result:?}"
    );

    for entry in std::fs::read_dir(dir.path()).expect("read_dir") {
        let entry = entry.expect("entry");
        let name = entry.file_name();
        let s = name.to_str().unwrap_or("");
        assert!(!s.ends_with(".tmp"), "temporary file left behind: {s}");
    }
}

#[test]
fn recipes_are_validated() {
    assert!(
        Recipe::parse(ISLE).is_ok(),
        "{:?}",
        Recipe::parse(ISLE).err()
    );
    let base = Recipe::parse(SMALL).expect("parses");
    type Change = Box<dyn Fn(&mut Recipe)>;
    let cases: Vec<(&str, Change)> = vec![
        ("size", Box::new(|r| r.size_m = 1000.0)),
        ("cell", Box::new(|r| r.cell_m = 30.0)),
        ("sample", Box::new(|r| r.sample_m = 0.3)),
        ("peak", Box::new(|r| r.peak_m = 0.0)),
        ("land", Box::new(|r| r.land.clear())),
        ("levels", Box::new(|r| r.erosion.iterations = vec![1; 7])),
        ("range", Box::new(|r| r.ranges[0].points.truncate(1))),
        (
            "volcano",
            Box::new(|r| r.volcano.as_mut().expect("has one").crater_radius_m = 1e4),
        ),
        ("talus", Box::new(|r| r.erosion.talus_deg = 90.0)),
        ("lake area", Box::new(|r| r.lakes.max_area_m2 = 1.0)),
        (
            "lava length",
            Box::new(|r| r.volcano.as_mut().expect("has one").lava_length_m = 0.0),
        ),
        (
            "lava width",
            Box::new(|r| r.volcano.as_mut().expect("has one").lava_width_m = 0.0),
        ),
        (
            "crater depth",
            Box::new(|r| r.volcano.as_mut().expect("has one").crater_depth_m = -1.0),
        ),
        ("size_z", Box::new(|r| r.size_z_m = Some(1000.0))),
        (
            "sea blob",
            Box::new(|r| {
                r.sea.push(crate::recipe::Blob {
                    centre: (0.0, 0.0),
                    radius_m: 0.0,
                });
            }),
        ),
        (
            "region",
            Box::new(|r| {
                r.regions.push(crate::recipe::Region {
                    centre: (0.0, 0.0),
                    radius_m: (0.0, 100.0),
                    angle_deg: 0.0,
                    temp_c: 0.0,
                    moisture: 0.0,
                    style: crate::RegionStyle::Normal,
                    relief_m: 0.0,
                });
            }),
        ),
        (
            "pinned lake",
            Box::new(|r| {
                r.lakes.pinned.push(crate::PinnedLake {
                    centre: (99999.0, 0.0),
                    radius_m: 100.0,
                    depth_m: 10.0,
                });
            }),
        ),
    ];
    for (name, change) in cases {
        let mut r = base.clone();
        change(&mut r);
        assert!(
            matches!(r.validate(), Err(TerrainError::Invalid(_))),
            "{name} accepted"
        );
    }
    assert!(matches!(
        Recipe::parse("(name: 1)"),
        Err(TerrainError::Parse(_))
    ));
}

/// The demo island, for the settlement and road tests (a few seconds to build).
fn isle() -> &'static World {
    static W: OnceLock<World> = OnceLock::new();
    W.get_or_init(|| {
        World::try_generate(&Recipe::parse(ISLE).expect("isle recipe parses"), 8)
            .expect("every isle site is reachable")
    })
}

/// Road profiles: sampled at most every metre, and never steeper than the
/// recipe's maximum grade off a marked bridge.
fn check_road_grades(w: &World) {
    let max_grade = w.recipe.roads.max_grade;
    assert!(!w.roads.is_empty(), "{}: world has roads", w.recipe.name);
    let mut checked = 0;
    for (r, road) in w.roads.iter().enumerate() {
        // The profile sampled every metre of horizontal length, with the
        // segment each sample lies on.
        let mut samples: Vec<(f64, [f64; 3], usize)> = Vec::new();
        let mut along = 0.0;
        let mut next = 0.0;
        for (i, pts) in road.points.windows(2).enumerate() {
            let [p0, p1] = [pts[0], pts[1]];
            let len = oxel_core::libm::hypot(p1[0] - p0[0], p1[2] - p0[2]);
            while next <= along + len {
                let t = if len > 0.0 { (next - along) / len } else { 0.0 };
                let p = [0, 1, 2].map(|k| p0[k] + (p1[k] - p0[k]) * t);
                samples.push((next, p, i));
                next += 1.0;
            }
            along += len;
        }
        for pair in samples.windows(2) {
            let ((s0, p0, i0), (s1, p1, i1)) = (pair[0], pair[1]);
            if (i0..=i1).any(|i| road.on_bridge(i)) {
                continue;
            }
            let grade = (p1[1] - p0[1]).abs() / (s1 - s0);
            assert!(
                grade <= max_grade + 1e-9,
                "{}: road {r} grade {grade:.4} > {max_grade} at {p0:?} -> {p1:?}",
                w.recipe.name
            );
            checked += 1;
        }
    }
    assert!(checked > 1000, "only {checked} metres of road checked");
}

#[test]
fn road_grades_never_exceed_max_grade_except_on_bridges() {
    check_road_grades(small());
    check_road_grades(isle());
    // The isle has a road climbing well above the plain, so the grade limit
    // binds somewhere.
    let climb = isle()
        .roads
        .iter()
        .map(|r| {
            let lo = r.points.iter().map(|p| p[1]).fold(f64::MAX, f64::min);
            let hi = r.points.iter().map(|p| p[1]).fold(f64::MIN, f64::max);
            hi - lo
        })
        .fold(0.0, f64::max);
    assert!(climb > 100.0, "the highest climb is {climb:.0} m");
}

#[test]
fn the_grade_test_catches_a_steep_road() {
    // A copy of the small world with one road point lifted fails the check.
    let mut w = small().clone();
    let road = &mut w.roads[0];
    let mid = (2..road.points.len() - 2)
        .find(|&i| !road.on_bridge(i - 1) && !road.on_bridge(i))
        .expect("a point off the bridges");
    road.points[mid][1] += 1.0;
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check_road_grades(&w)));
    assert!(caught.is_err(), "a 1 m bump passed the grade check");
}

/// Every road point over a river's water lies on a marked bridge.
fn check_river_crossings(w: &World) -> usize {
    let mut crossings = 0;
    for (r, road) in w.roads.iter().enumerate() {
        for (i, p) in road.points.iter().enumerate() {
            if w.river_within(p[0], p[2], 0.0).is_none() {
                continue;
            }
            crossings += 1;
            let bridged = road.on_bridge(i) || (i > 0 && road.on_bridge(i - 1));
            assert!(
                bridged,
                "{}: road {r} point {i} at ({:.1}, {:.1}) crosses a river off any bridge",
                w.recipe.name, p[0], p[2]
            );
        }
    }
    crossings
}

#[test]
fn roads_cross_rivers_only_on_bridges() {
    check_river_crossings(small());
    let isle_crossings = check_river_crossings(isle());
    assert!(isle_crossings > 0, "no isle road crosses a river");
    let bridges: usize = isle().roads.iter().map(|r| r.bridges.len()).sum();
    assert!(bridges > 0, "the isle has no bridges");
}

/// Every site is reachable from every other by road, the network has a
/// spanning tree plus the recipe's loops, and pins are kept exactly.
fn check_reachable(w: &World) {
    let n = w.sites.len();
    let tree = n.saturating_sub(1);
    let loops = usize::try_from(w.recipe.roads.extra_loop_edges).expect("fits");
    let max_edges = n * n.saturating_sub(1) / 2;
    assert_eq!(
        w.roads.len(),
        (tree + loops).min(max_edges),
        "{}: {n} sites",
        w.recipe.name
    );
    check_sites_connected(w);
}

#[test]
fn every_site_is_reachable_by_road_and_pinned_sites_kept() {
    check_reachable(small());
    check_reachable(isle());
    assert!(small().sites.len() >= 3, "small has its villages");
    assert!(isle().sites.len() >= 6, "isle has its towns and villages");
}

fn check_sites_connected(w: &World) {
    let settlements = &w.recipe.settlements;
    assert!(!w.sites.is_empty(), "world has settlement sites");

    // 1. Pinned sites are placed where requested
    for pin in &settlements.pinned {
        let found = w.sites.iter().any(|s| {
            s.name == pin.name
                && s.kind == pin.kind
                && (s.centre.0 - pin.centre.0).abs() < 1e-3
                && (s.centre.1 - pin.centre.1).abs() < 1e-3
        });
        assert!(
            found,
            "pinned site {} not found at exact location",
            pin.name
        );
    }

    // 2. Graph connectivity test: every site reachable from every other site
    let n = w.sites.len();
    if n > 1 {
        let mut adj = vec![Vec::new(); n];
        for road in &w.roads {
            let p_first = road.points.first().expect("points");
            let p_last = road.points.last().expect("points");
            let find_site = |pt: &[f64; 3]| {
                w.sites.iter().position(|s| {
                    oxel_core::libm::hypot(s.centre.0 - pt[0], s.centre.1 - pt[2]) < 1.0
                })
            };
            if let (Some(u), Some(v)) = (find_site(p_first), find_site(p_last))
                && u != v
            {
                adj[u].push(v);
                adj[v].push(u);
            }
        }

        // BFS from site 0:
        let mut visited = vec![false; n];
        let mut queue = std::collections::VecDeque::new();
        visited[0] = true;
        queue.push_back(0);
        while let Some(curr) = queue.pop_front() {
            for &nxt in &adj[curr] {
                if !visited[nxt] {
                    visited[nxt] = true;
                    queue.push_back(nxt);
                }
            }
        }
        for (i, &vis) in visited.iter().enumerate() {
            assert!(
                vis,
                "site {} ({}) is not reachable by road",
                w.sites[i].name, w.sites[i].kind
            );
        }
    }
}

#[test]
fn platform_slopes_and_edge_blends_meet_limits() {
    let mut checked = 0;
    checked += check_platforms(small());
    checked += check_platforms(isle());
    assert!(checked > 100_000, "only {checked} steps checked");
}

#[test]
fn the_platform_test_catches_a_steep_blend() {
    // The same world with every blend margin cut to 2 m has steps far above
    // a walker's.
    let mut w = small().clone();
    for s in &mut w.sites {
        s.blend_m = 2.0;
    }
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check_platforms(&w)));
    assert!(caught.is_err(), "2 m blends passed the step check");
}

/// Height every sample of a site and its blend, and every road point off a
/// bridge, keeps above any water surface (C1, C2).
const DRY_M: f64 = 0.5;

/// Inside each footprint the ground slopes under the kind's limit; across
/// the platform and its blend every sample is dry ground at least
/// [`DRY_M`] above any water, and no off-road step between neighbouring
/// samples exceeds a walker's step height. Returns the number of steps checked.
fn check_platforms(w: &World) -> usize {
    use crate::settlement::WALKER_STEP_M;
    assert!(!w.sites.is_empty(), "world has settlement sites");
    let mut checked = 0;
    for site in &w.sites {
        // 1. Slope inside platform plane is under kind's limit:
        let (gx, gz) = site.platform_gradient;
        let plane_slope = oxel_core::libm::hypot(gx, gz);
        assert!(
            plane_slope <= site.max_slope + 1e-4,
            "site {} ({:?}) plane slope {plane_slope:.4} exceeds limit {:.4}",
            site.name,
            site.kind,
            site.max_slope
        );

        // 2. Sample chunks covering the platform and its edge blend.
        // No step between neighbouring samples may exceed a walker's step height.
        let r_bound = site.radius_m + site.blend_m;
        let corner = |offset| {
            oxel_core::scene::containing(oxel_core::glam::DVec3::new(
                site.centre.0 + offset,
                0.0,
                site.centre.1 + offset,
            ))
            .and_then(oxel_core::scene::indices)
            .expect("test platform lies inside the chunk grid")
        };
        let min = corner(-r_bound);
        let max = corner(r_bound);
        for cz in min[2]..=max[2] {
            for cx in min[0]..=max[0] {
                let chunk = w.chunk(cx, cz);
                let (x0, z0) = chunk.origin();
                let side = chunk.side;
                for row in 0..side {
                    for col in 0..side {
                        let wx = x0 + crate::flow::fu(col) * chunk.spacing;
                        let wz = z0 + crate::flow::fu(row) * chunk.spacing;
                        let dist = oxel_core::libm::hypot(wx - site.centre.0, wz - site.centre.1);
                        if dist > r_bound {
                            continue;
                        }
                        let idx = row * side + col;
                        let h = f64::from(chunk.heights[idx]);
                        // The platform and its blend are dry ground: no water,
                        // no river bed, and clear of any water surface nearby.
                        assert!(
                            chunk.water[idx] == WaterKind::None
                                && chunk.masks[idx][crate::Surface::Bed as usize] <= 128,
                            "{}: ({wx:.1}, {wz:.1}) by site {} is under water or in a river bed",
                            w.recipe.name,
                            site.name
                        );
                        if let Some(s) = w.water_surface_at(wx, wz) {
                            assert!(
                                h >= s + DRY_M - 1e-3,
                                "{}: ({wx:.1}, {wz:.1}) by site {} is {:.2} m above water",
                                w.recipe.name,
                                site.name,
                                h - s
                            );
                        }
                        // Road beds and verges are held to their grade instead.
                        let dry = |i: usize| chunk.road_masks[i] == [0, 0];
                        if !dry(idx) {
                            continue;
                        }
                        let mut next = Vec::new();
                        if col + 1 < side {
                            next.push((idx + 1, wx + chunk.spacing, wz));
                        }
                        if row + 1 < side {
                            next.push((idx + side, wx, wz + chunk.spacing));
                        }
                        for (j, jx, jz) in next {
                            if !dry(j) {
                                continue;
                            }
                            let step = (f64::from(chunk.heights[j]) - h).abs();
                            // f32 heights carry about 4 µm of rounding at these values.
                            assert!(
                                step <= WALKER_STEP_M + 1e-4,
                                "{}: step {step:.4} m > {WALKER_STEP_M} m at ({wx:.1}, {wz:.1}) by site {}",
                                w.recipe.name,
                                site.name
                            );
                            let dj = oxel_core::libm::hypot(jx - site.centre.0, jz - site.centre.1);
                            if dist <= site.radius_m && dj <= site.radius_m {
                                let slope = step / chunk.spacing;
                                assert!(
                                    slope <= site.max_slope + 1e-4,
                                    "{}: slope {slope:.4} > {} inside {} at ({wx:.1}, {wz:.1})",
                                    w.recipe.name,
                                    site.max_slope,
                                    site.name
                                );
                            }
                            checked += 1;
                        }
                    }
                }
            }
        }
    }
    checked
}

/// True if segment `i - 1` or `i` of `road` is on a bridge deck: point `i`
/// is on or at the end of a bridge.
fn at_bridge(road: &crate::Road, i: usize) -> bool {
    road.on_bridge(i) || (i > 0 && road.on_bridge(i - 1))
}

/// Every road point off a bridge has its bed at least [`DRY_M`] above any
/// water surface there, both ends included, and no bridge is longer than
/// the recipe allows. Returns the number of points checked beside water.
fn check_dry_roads(w: &World) -> usize {
    let mut beside = 0;
    for (r, road) in w.roads.iter().enumerate() {
        for b in &road.bridges {
            assert!(
                b.length_m <= w.recipe.roads.max_bridge_length_m,
                "{}: road {r} has a {:.0} m bridge",
                w.recipe.name,
                b.length_m
            );
        }
        let last = road.points.len() - 1;
        for (i, p) in road.points.iter().enumerate() {
            let end = i == 0 || i == last;
            if at_bridge(road, i) && !end {
                continue;
            }
            if let Some(s) = w.water_surface_at(p[0], p[2]) {
                beside += 1;
                assert!(
                    p[1] >= s + DRY_M - 1e-9,
                    "{}: road {r} point {i} at ({:.1}, {:.1}) is {:.2} m above water",
                    w.recipe.name,
                    p[0],
                    p[2],
                    p[1] - s
                );
            }
        }
    }
    beside
}

#[test]
fn roads_stay_dry_off_bridges_and_bridges_stay_short() {
    let beside = check_dry_roads(small()) + check_dry_roads(isle());
    assert!(beside > 0, "no road point comes near water");
}

/// Outside bridges and site pads every road bed lies within `max_cut_m` of
/// the natural ground. Returns the deepest cut or fill.
fn check_cuts(w: &World) -> f64 {
    let max_cut = w.recipe.roads.max_cut_m;
    let mut deepest: f64 = 0.0;
    for (r, road) in w.roads.iter().enumerate() {
        for (i, p) in road.points.iter().enumerate() {
            let on_pad = w.sites.iter().any(|s| {
                oxel_core::libm::hypot(p[0] - s.centre.0, p[2] - s.centre.1) <= s.radius_m
            });
            if at_bridge(road, i) || on_pad {
                continue;
            }
            let cut = (p[1] - w.ground_height_at(p[0], p[2])).abs();
            assert!(
                cut <= max_cut + 1e-9,
                "{}: road {r} point {i} at ({:.1}, {:.1}) cuts or fills {cut:.2} m",
                w.recipe.name,
                p[0],
                p[2]
            );
            deepest = deepest.max(cut);
        }
    }
    deepest
}

#[test]
fn road_beds_stay_within_max_cut_of_the_ground() {
    let deepest = check_cuts(small()).max(check_cuts(isle()));
    assert!(
        deepest > 0.5,
        "no road cuts or fills at all ({deepest:.2} m)"
    );
}

/// A copy of the small world with one change to its first road, and the
/// index of a point on that road away from bridges and pads.
fn small_with_road_point(change: impl Fn(&mut [f64; 3])) -> World {
    let mut w = small().clone();
    let sites = w.sites.clone();
    let road = &mut w.roads[0];
    let mid = (1..road.points.len() - 1)
        .find(|&i| {
            let p = road.points[i];
            !at_bridge(road, i)
                && !road.on_bridge(i + 1)
                && sites.iter().all(|s| {
                    oxel_core::libm::hypot(p[0] - s.centre.0, p[2] - s.centre.1) > s.radius_m + 5.0
                })
        })
        .expect("a point off bridges and pads");
    change(&mut road.points[mid]);
    w
}

#[test]
fn the_road_checks_catch_deep_cuts_and_wet_beds() {
    let deep = small_with_road_point(|p| p[1] -= 5.0);
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check_cuts(&deep)));
    assert!(caught.is_err(), "a 5 m cut passed the cut check");

    // A point moved into the middle of a lake, below its level.
    let w = small();
    let lake = (0..w.kind.len())
        .find(|&i| w.kind[i] == CellKind::Lake)
        .expect("small has a lake");
    let level = f64::from(w.lakes[w.lake[lake] as usize - 1].level);
    let (lx, lz) = crate::flow::Grid {
        nx: w.nx,
        nz: w.nz,
        cell: w.cell,
        half_x: w.half_x,
        half_z: w.half_z,
    }
    .centre(lake);
    let wet = small_with_road_point(|p| *p = [lx, level - 1.0, lz]);
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check_dry_roads(&wet)));
    assert!(caught.is_err(), "a bed under a lake passed the dry check");
}

#[test]
fn the_platform_test_catches_a_flooded_pad() {
    // Haven moved into a lake with its pad under the lake's level.
    let mut w = small().clone();
    let lake = (0..w.kind.len())
        .find(|&i| w.kind[i] == CellKind::Lake)
        .expect("small has a lake");
    let level = f64::from(w.lakes[w.lake[lake] as usize - 1].level);
    let centre = crate::flow::Grid {
        nx: w.nx,
        nz: w.nz,
        cell: w.cell,
        half_x: w.half_x,
        half_z: w.half_z,
    }
    .centre(lake);
    let site = &mut w.sites[0];
    site.centre = centre;
    site.footprint = site
        .footprint
        .iter()
        .map(|&(x, z)| (x - site.centre.0 + centre.0, z - site.centre.1 + centre.1))
        .collect();
    site.platform_height = level - 2.0;
    site.platform_gradient = (0.0, 0.0);
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check_platforms(&w)));
    assert!(
        caught.is_err(),
        "a pad under a lake passed the platform check"
    );
}

#[test]
fn a_pin_over_water_fails_to_generate() {
    let w = small();
    let lake = (0..w.kind.len())
        .find(|&i| w.kind[i] == CellKind::Lake)
        .expect("small has a lake");
    let centre = crate::flow::Grid {
        nx: w.nx,
        nz: w.nz,
        cell: w.cell,
        half_x: w.half_x,
        half_z: w.half_z,
    }
    .centre(lake);
    let mut r = w.recipe.clone();
    r.settlements.pinned.push(crate::recipe::PinnedSite {
        name: "Drowned".into(),
        kind: "village".into(),
        centre,
        terrace_m: 0.0,
    });
    match World::try_generate(&r, 4) {
        Err(TerrainError::BadPin { name, problem }) => {
            assert_eq!(name, "Drowned");
            assert!(
                problem.contains("water") || problem.contains("lake"),
                "{problem}"
            );
        }
        other => panic!("a pin in a lake gave {:?}", other.map(|w| w.sites.len())),
    }
}

/// A test road through `corners` (x, z), sampled every metre and climbing
/// `grade` metres per metre of length.
fn test_road(corners: &[(f64, f64)], grade: f64) -> crate::Road {
    let mut points = Vec::new();
    let mut along = 0.0;
    for pair in corners.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let len = oxel_core::libm::hypot(b.0 - a.0, b.1 - a.1);
        let mut s = 0.0;
        while s < len {
            let t = s / len;
            points.push([
                a.0 + (b.0 - a.0) * t,
                (along + s) * grade,
                a.1 + (b.1 - a.1) * t,
            ]);
            s += 1.0;
        }
        along += len;
    }
    let end = corners[corners.len() - 1];
    points.push([end.0, along * grade, end.1]);
    crate::Road {
        kind: crate::RoadKind::Path,
        width_m: 3.5,
        verge_m: 2.5,
        points,
        bridges: Vec::new(),
    }
}

#[test]
fn switchbacks_are_climbing_reversals() {
    use crate::road::switchbacks;
    // A hairpin: 200 m east, a 20 m step north, 200 m back west.
    let hairpin = [
        (0.0, 0.0),
        (200.0, 0.0),
        (208.0, 10.0),
        (200.0, 20.0),
        (0.0, 20.0),
    ];
    let found = switchbacks(&test_road(&hairpin, 0.1));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].turn_deg >= 120.0 && found[0].climb_m >= 15.0);
    assert!(found[0].at.0 > 190.0, "the tip is at the turn: {found:?}");
    // The same hairpin on the flat, a climbing right angle, a straight climb.
    assert!(switchbacks(&test_road(&hairpin, 0.0)).is_empty());
    let bend = [(0.0, 0.0), (200.0, 0.0), (200.0, 200.0)];
    assert!(switchbacks(&test_road(&bend, 0.1)).is_empty());
    assert!(switchbacks(&test_road(&[(0.0, 0.0), (400.0, 0.0)], 0.1)).is_empty());
}

#[test]
fn the_isle_has_a_switchback() {
    let w = isle();
    let found: Vec<_> = w.roads.iter().flat_map(crate::road::switchbacks).collect();
    assert!(!found.is_empty(), "no isle road switches back");
    for s in &found {
        assert!(s.turn_deg >= 120.0 && s.climb_m >= 15.0, "{s:?}");
    }
}

#[test]
fn rectangular_world_with_sea_carving_regions_pinned_lakes_and_island_roads() {
    use crate::Biome;
    let ron = r#"(
        name: "archipelago",
        seed: 77,
        size_m: 3072,
        size_z_m: Some(2048),
        cell_m: 16,
        sample_m: 1,
        sea_level_m: 0,
        peak_m: 240,
        land: [
            (centre: (-880, 0), radius_m: 700),
            (centre: (650, 0), radius_m: 840),
        ],
        sea: [
            (centre: (-120, 0), radius_m: 280),
        ],
        coast: (noise: 0.12, scale_m: 700, shelf_depth_m: 40, shelf_width_m: 400),
        ranges: [
            (points: [(200, -480), (950, -480)], width_m: 340, uplift: 0.9),
        ],
        hills: 0.08,
        plains: [
            (centre: (-880, 0), radius_m: 620, flatten: 0.95),
            (centre: (650, 180), radius_m: 680, flatten: 0.95),
        ],
        regions: [
            (centre: (-880, 0), radius_m: (620, 560), style: Volcanic, temp_c: 4.0, moisture: -0.3),
            (centre: (-1080, 150), radius_m: (180, 180), style: Lush, temp_c: 0.0, moisture: 0.8),
            (centre: (420, 260), radius_m: (360, 280), style: Mesas, temp_c: 4.0, moisture: -0.4, relief_m: 35.0),
            (centre: (960, 220), radius_m: (380, 320), style: Dunes, temp_c: 10.0, moisture: -0.8, relief_m: 14.0),
        ],
        lakes: (
            count: 0,
            pinned: [
                (centre: (-1080, 150), radius_m: 85, depth_m: 12),
                (centre: (960, 220), radius_m: 95, depth_m: 14),
            ],
            radius_m: (120, 250),
            depth_m: (10, 20),
            min_depth_m: 2,
            min_area_m2: 10000,
        ),
        rivers: (min_catchment_km2: 0.8, width_m_per_sqrt_km2: 3.0, min_width_m: 2.0, max_width_m: 24, depth_per_width: 0.08),
        climate: (wind_from_deg: 250, sea_level_temp_c: 14, lapse_c_per_km: 6.5, north_south_c: 2, snow_temp_c: -1, rain_shadow: 0.4),
        erosion: (
            iterations: [40, 16, 6],
            time_step_yr: 15000,
            uplift_m_per_yr: 0.0005,
            erodibility: 0.000005,
            diffusion_m2_per_yr: 0.02,
            post_iterations: 2,
            talus_deg: 36,
            thermal_passes: 24,
        ),
        detail: (amplitude_m: 1.0, rock_amplitude_m: 3.0, scale_m: 40),
        settlements: (
            kinds: [
                (name: "town", count: 0, radius_m: 40, max_slope: 0.08, blend_m: 30, min_spacing_m: 250, height_range_m: (4, 300), water: None, tier: 1),
            ],
            pinned: [
                (name: "WestA", kind: "town", centre: (-760, -180), terrace_m: 0),
                (name: "WestB", kind: "town", centre: (-760, 180), terrace_m: 0),
                (name: "EastA", kind: "town", centre: (520, -40), terrace_m: 0),
                (name: "EastB", kind: "town", centre: (780, 40), terrace_m: 0),
            ],
            min_spacing_m: 200,
        ),
        roads: (max_grade: 0.16, per_landmass: true),
    )"#;
    let recipe = Recipe::parse(ron).expect("archipelago recipe parses");
    let one = World::try_generate(&recipe, 1).expect("generates with per_landmass");
    let three = World::try_generate(&recipe, 3).expect("generates on 3 threads");
    assert_eq!(one.nx, 192);
    assert_eq!(one.nz, 128);
    assert_eq!(one.half_x, 1536.0);
    assert_eq!(one.half_z, 1024.0);
    assert_eq!(
        one.hash(),
        three.hash(),
        "rectangular world is deterministic"
    );
    assert_eq!(one.chunk_range_x(), (-24, 24));
    assert_eq!(one.chunk_range_z(), (-16, 16));

    // Carved strait stays ocean.
    let strait = one.cell_at(-120.0, 0.0).expect("in bounds");
    assert_eq!(one.kind[strait], CellKind::Ocean, "sea blob carved strait");

    // Both islands routed their own roads (at least 2 roads total, one on each side).
    let west_roads = one
        .roads
        .iter()
        .filter(|r| r.points[0][0] < -200.0 && r.points.last().unwrap()[0] < -200.0)
        .count();
    let east_roads = one
        .roads
        .iter()
        .filter(|r| r.points[0][0] > 200.0 && r.points.last().unwrap()[0] > 200.0)
        .count();
    assert!(
        west_roads >= 1 && east_roads >= 1,
        "west={west_roads}, east={east_roads}"
    );

    // Without per_landmass, the separated island pins fail as Unreachable.
    let mut single = recipe.clone();
    single.roads.per_landmass = false;
    assert!(matches!(
        World::try_generate(&single, 2),
        Err(TerrainError::Unreachable(_))
    ));

    // Authored biomes and pinned lakes exist.
    assert!(
        one.biome.contains(&Biome::Volcanic),
        "volcanic region present"
    );
    assert!(one.biome.contains(&Biome::Desert), "desert region present");
    assert!(
        one.biome.contains(&Biome::Badlands),
        "badlands region present"
    );
    assert!(
        one.lakes.len() >= 2,
        "pinned lakes filled: {}",
        one.lakes.len()
    );
    // Lush oasis inside volcanic island clears volcanic biome around the oasis shore.
    let oasis_lush = (0..one.nx * one.nz)
        .filter(|&i| {
            let (x, z) = one.cell_centre(i);
            let d = oxel_core::libm::hypot(x - (-1080.0), z - 150.0);
            d < 190.0
                && matches!(
                    one.biome[i],
                    Biome::Forest | Biome::Grassland | Biome::Wetland
                )
        })
        .count();
    assert!(
        oasis_lush > 10,
        "lush crater oasis grew vegetation ({oasis_lush} cells)"
    );

    // Cache round-trip preserves rectangular world bit-identically.
    let dir = tempfile::tempdir().expect("tempdir");
    let (_, cached0) = World::load_or_generate(&recipe, dir.path(), 2).expect("save");
    let (loaded, cached1) = World::load_or_generate(&recipe, dir.path(), 2).expect("load");
    assert!(!cached0 && cached1);
    assert_eq!(loaded.nx, one.nx);
    assert_eq!(loaded.nz, one.nz);
    assert_eq!(loaded.hash(), one.hash());
}

#[test]
fn rich_surfaces_micro_relief_shore_info_and_streets() {
    use crate::{Surface, WaterKind};
    let mut recipe = Recipe::parse(SMALL).expect("small recipe");
    let base = World::try_generate(&recipe, 2).expect("base world");
    let base_chunk = base.chunk(0, 0);
    // Defaults keep extended masks strictly zero.
    assert!(
        base_chunk
            .masks
            .iter()
            .all(|m| m[Surface::Moss as usize] == 0
                && m[Surface::Mud as usize] == 0
                && m[Surface::Gravel as usize] == 0
                && m[Surface::Redrock as usize] == 0)
    );

    recipe.detail.micro_amplitude_m = 0.6;
    recipe.detail.rich_surfaces = true;
    recipe.settlements.streets = true;
    let rich = World::try_generate(&recipe, 2).expect("rich world");
    assert!(
        rich.roads.len() > base.roads.len(),
        "settlements.streets adds intra-settlement streets: {} vs {}",
        rich.roads.len(),
        base.roads.len()
    );
    // Intra-settlement streets remain dry on their site platform, and on a large
    // (r >= 70 m) site every inter-spoke footpath anchors both endpoints squarely
    // onto actual sampled spoke road points.
    for street in &rich.roads[base.roads.len()..] {
        for p in &street.points {
            assert!(
                rich.water_surface_at(p[0], p[2]).is_none(),
                "street point ({:.1}, {:.1}) fell into water",
                p[0],
                p[2]
            );
        }
    }
    let mut wide_site_world = rich.clone();
    wide_site_world.sites[0].radius_m = 75.0;
    let streets = crate::road::settlement_streets(&wide_site_world, &base.roads);
    assert!(
        !streets.is_empty(),
        "settlements.streets adds intra-settlement streets"
    );
    for street in &streets {
        for p in &street.points {
            assert!(
                rich.water_surface_at(p[0], p[2]).is_none(),
                "street point ({:.1}, {:.1}) fell into water",
                p[0],
                p[2]
            );
        }
    }
    let spoke_pts: Vec<[f64; 3]> = streets
        .iter()
        .filter(|r| r.kind == crate::RoadKind::Main && (r.width_m - 3.6).abs() < 0.05)
        .flat_map(|r| r.points.iter().copied())
        .collect();
    assert!(
        !spoke_pts.is_empty(),
        "expected r>=70 m site to emit spokes"
    );
    let mut footpaths = 0;
    for path in streets
        .iter()
        .filter(|r| r.kind == crate::RoadKind::Path && (r.width_m - 2.3).abs() < 0.05)
    {
        footpaths += 1;
        for end in [path.points.first().unwrap(), path.points.last().unwrap()] {
            let best = spoke_pts
                .iter()
                .map(|m| oxel_core::libm::hypot(m[0] - end[0], m[2] - end[2]))
                .fold(f64::INFINITY, f64::min);
            assert!(
                best < 1e-6,
                "footpath endpoint ({:.3}, {:.3}) missed spoke centreline by {best:.4} m",
                end[0],
                end[2]
            );
        }
    }
    assert!(
        footpaths > 0,
        "expected r>=70 m site to emit inter-spoke footpaths"
    );
    // S6: A coastal site where a footpath arc would hit water must not emit a partial
    // dangling footpath; every emitted footpath must still anchor at both spokes.
    let mut coastal_world = rich.clone();
    coastal_world.sites[0].centre = (-581.0, -1477.0);
    coastal_world.sites[0].radius_m = 75.0;
    let coastal_streets = crate::road::settlement_streets(&coastal_world, &base.roads);
    let coastal_spokes: Vec<[f64; 3]> = coastal_streets
        .iter()
        .filter(|r| r.kind == crate::RoadKind::Main && (r.width_m - 3.6).abs() < 0.05)
        .flat_map(|r| r.points.iter().copied())
        .collect();
    for path in coastal_streets
        .iter()
        .filter(|r| r.kind == crate::RoadKind::Path && (r.width_m - 2.3).abs() < 0.05)
    {
        for end in [path.points.first().unwrap(), path.points.last().unwrap()] {
            let best = coastal_spokes
                .iter()
                .map(|m| oxel_core::libm::hypot(m[0] - end[0], m[2] - end[2]))
                .fold(f64::INFINITY, f64::min);
            assert!(
                best < 1e-6,
                "coastal footpath endpoint ({:.3}, {:.3}) missed spoke centreline by {best:.4} m",
                end[0],
                end[2]
            );
        }
    }
    // Seabed ripples fade smoothly across base == sea - 0.8 (no step jump).
    let sea = rich.recipe.sea_level_m;
    let mut crossed = false;
    for iz in -40..40 {
        let z = f64::from(iz) * 40.0;
        let mut prev_h = None;
        for ix in -400..400 {
            let x = f64::from(ix) * 0.5;
            let h = rich.height_at(x, z);
            if let Some(ph) = prev_h
                && ((ph >= sea - 0.8 && h < sea - 0.8) || (ph < sea - 0.8 && h >= sea - 0.8))
            {
                let h_before = rich.height_at(x - 0.05, z);
                let h_after = rich.height_at(x + 0.05, z);
                assert!(
                    (h_after - h_before).abs() < 0.06,
                    "seabed height discontinuity across sea - 0.8 at ({x:.2}, {z:.2}): {h_before:.4} -> {h_after:.4}"
                );
                crossed = true;
            }
            prev_h = Some(h);
        }
        if crossed {
            break;
        }
    }
    assert!(crossed, "expected coastline crossing sea - 0.8");
    let mut saw_extended = false;
    let mut height_diff = 0.0_f64;
    for cz in -3..=3 {
        for cx in -3..=3 {
            let c0 = base.chunk(cx, cz);
            let c1 = rich.chunk(cx, cz);
            for (h0, h1) in c0.heights.iter().zip(&c1.heights) {
                height_diff = height_diff.max(f64::from((*h1 - *h0).abs()));
            }
            for m in &c1.masks {
                if m[Surface::Moss as usize] > 0
                    || m[Surface::Mud as usize] > 0
                    || m[Surface::Gravel as usize] > 0
                    || m[Surface::Redrock as usize] > 0
                {
                    saw_extended = true;
                }
            }
        }
    }
    assert!(
        saw_extended,
        "rich_surfaces populates extended surface masks"
    );
    assert!(
        height_diff > 0.05,
        "micro_amplitude_m modulates fine terrain heights (max diff {height_diff:.4} m)"
    );

    // shore_info reports dry land at a site centre and positive depth in ocean.
    let dry_site = rich.sites[0].centre;
    let dry = rich.shore_info(dry_site.0, dry_site.1);
    assert_eq!(dry.water, WaterKind::None);
    assert_eq!(dry.depth, 0.0);
    let ocean = rich.shore_info(-rich.half_x + 32.0, -rich.half_z + 32.0);
    assert!(ocean.depth > 0.0 && ocean.water == WaterKind::Sea);
    assert!(
        ocean.nearest_shore_m() > 38.0,
        "deep offshore ocean must report distance back to dry land, got {:.1} m",
        ocean.nearest_shore_m()
    );
}
