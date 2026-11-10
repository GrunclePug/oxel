//! Determinism, seam, drainage and cache tests on the small test world.

use std::sync::OnceLock;

use crate::{CellKind, Chunk, Recipe, TerrainError, WaterKind, World};

const SMALL: &str = include_str!("../recipes/small.ron");
const ISLE: &str = include_str!("../recipes/isle.ron");

fn small() -> &'static World {
    static W: OnceLock<World> = OnceLock::new();
    W.get_or_init(|| World::generate(&Recipe::parse(SMALL).expect("small recipe parses"), 4))
}

/// Chunks hashed by the determinism test: centre, west coast, range,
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
/// only when generation changes on purpose (bump GENERATOR_VERSION too).
const PINNED: u64 = 0x8bc9_fba1_b853_dbdb;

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

fn edge_eq(a: &Chunk, ia: usize, b: &Chunk, ib: usize) -> bool {
    a.heights[ia].to_bits() == b.heights[ib].to_bits()
        && a.normals[ia] == b.normals[ib]
        && a.masks[ia] == b.masks[ib]
        && a.water[ia] == b.water[ib]
        && a.water_level[ia].to_bits() == b.water_level[ib].to_bits()
}

#[test]
fn neighbouring_chunks_share_their_edges() {
    let w = small();
    // A 4x4 block over the coast, a river and the plain; and one on the volcano.
    for (bx, bz) in [(-12, 2), (9, 9)] {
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
            -w.half + (fu(i % w.n) + 0.5) * w.cell,
            -w.half + (fu(i / w.n) + 0.5) * w.cell,
        )
    };
    let in_crater = |i: usize| {
        let (x, z) = cell_xz(i);
        let (dx, dz) = (x - v.centre.0, z - v.centre.1);
        dx * dx + dz * dz < v.crater_radius_m * v.crater_radius_m
    };
    let crater: Vec<usize> = (0..w.n * w.n).filter(|&i| in_crater(i)).collect();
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
    let len = w.n * w.n;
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
                        || c / w.n == 0
                        || c % w.n == 0
                        || c / w.n == w.n - 1
                        || c % w.n == w.n - 1,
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
        let cells: Vec<usize> = (0..w.n * w.n).filter(|&i| w.lake[i] == id).collect();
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
