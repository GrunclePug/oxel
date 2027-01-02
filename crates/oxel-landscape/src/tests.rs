//! Determinism, seam, drainage and cache tests on the small test world.

use std::sync::OnceLock;

use crate::{CellKind, Recipe, TerrainError, World};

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
    let mut h = crate::surface::Fnv::new();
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
    use oxel_chunks::{Address, CubeSource};
    let w = std::sync::Arc::new(small().clone());
    let [lake, sea] = wet_chunks(&w);
    let coords: Vec<Address> = [lake, sea, (0, 0), (11, 11), (lake.0 + 1, lake.1)]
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
fn the_required_set_is_the_block_around_each_character() {
    use oxel_chunks::Address;
    use oxel_core::glam::DVec3;
    let one = crate::required_around(&[DVec3::new(10.0, 300.0, -10.0)], 1);
    // Ascending chunk order: by x, then z.
    let want: Vec<Address> = [-1, 0, 1]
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
    use oxel_chunks::{Address, Residency};
    let w = std::sync::Arc::new(small().clone());
    let [lake, _] = wet_chunks(&w);
    let coords: Vec<Address> = (-1..=1)
        .flat_map(|dz| {
            (-1..=1).map(move |dx| oxel_core::scene::address(lake.0 + dx, 0, lake.1 + dz))
        })
        .collect();
    let mut chunks =
        Residency::new(crate::TerrainSource::new(std::sync::Arc::clone(&w))).expect("loader");
    let mut reversed = coords.clone();
    reversed.reverse();
    chunks.require(&reversed).expect("loads");
    let view = chunks.view();
    let a = crate::water(&view, &coords);
    let b = crate::water(&view, &reversed);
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
    assert!(crate::water(&view, &far).bodies.is_empty());
}

#[test]
fn a_course_crossing_two_columns_keeps_its_id_and_ribbon() {
    use oxel_chunks::{Address, Residency};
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
                .map(Address::surface)
                .collect();
            coords.sort_unstable();
            coords.dedup();
            (coords.len() >= 2).then_some((id, river, coords))
        })
        .expect("a river crossing chunk boundaries");
    let mut chunks = Residency::new(crate::TerrainSource::new(w)).unwrap();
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
    let water = crate::water(&view, &coords);
    assert_eq!(
        water
            .bodies
            .iter()
            .filter(|b| matches!(b, WaterBody::River(r) if r.shares_course(&river)))
            .count(),
        1
    );
    assert_eq!(water, crate::water(&view, &reverse));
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
