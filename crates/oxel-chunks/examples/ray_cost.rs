//! Spatial cost and a deterministic picture-latency experiment. No clocks.
use oxel_chunks::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

const Q: u16 = 26;
fn a(x: i128, y: i128, z: i128) -> Address {
    Address::flat(8, [x, y, z])
}
fn open(dir: &tempfile::TempDir, name: &str) -> io::Result<WorldStore> {
    WorldStore::open(
        dir.path().join(name),
        8,
        42,
        1,
        &[Quantity {
            id: Q,
            merge: Merge::RayReplace,
        }],
    )
}

fn save(db: &WorldStore, bricks: &[(Address, RayBands)]) -> io::Result<(Commit, usize)> {
    let edits = bricks
        .iter()
        .flat_map(|(a, b)| b.edits(*a, Q))
        .collect::<Vec<_>>();
    let p = db.prepare(db.head()?, &edits, &[])?;
    let bytes = p.bytes();
    Ok((db.publish(p)?, bytes))
}

fn dug(dir: &tempfile::TempDir, cave: bool) -> io::Result<()> {
    let name = if cave { "cave" } else { "tunnel" };
    let db = open(dir, name)?;
    let sq = |v: f32| v * v;
    let void = |[x, y, z]: [i32; 3]| {
        let [i, j, k] = [x, y, z].map(|n| n as f32 + 0.5);
        if cave {
            sq((i - 64.) / 26.) + sq((j - 16.) / 13.) + sq((k - 16.) / 10.) < 1.
        } else {
            sq(j - 16.) + sq(k - 16.) < 25.
        }
    };
    let mut bricks = vec![];
    let mut walls = 0;
    for x in 0..8 {
        for y in 0..2 {
            for z in 0..2 {
                let mut touched = false;
                let brick = RayBrick::volume(|p| {
                    let cell = std::array::from_fn(|k| [x, y, z][k] * 16 + p[k] as i32);
                    let air = void(cell);
                    if air {
                        touched = true;
                        for k in 0..3 {
                            for d in [-1, 1] {
                                let mut q = cell;
                                q[k] += d;
                                walls += usize::from(!void(q));
                            }
                        }
                    }
                    Voxel {
                        material: u16::from(!air),
                        density: 0,
                    }
                });
                if touched {
                    bricks.push((a(x.into(), y.into(), z.into()), brick.encode()));
                }
            }
        }
    }
    let area = walls as f64 * 0.25 * 0.25;
    let (c, staged) = save(&db, &bricks)?;
    let mut queue = vec![c.root];
    let mut seen = BTreeSet::new();
    let mut bytes = 0;
    while let Some(id) = queue.pop() {
        if seen.insert(id) {
            let data = db.object(id)?.expect("committed object");
            bytes += data.len();
            queue.extend(Object::decode(&data)?.links());
        }
    }
    let mut cache = db.rays(c, a(0, 0, 0), [8; 3], 0.25, Q)?;
    let mut calls = 0;
    let mut steps = 0;
    let mut visits = 0;
    let mut hits = 0;
    for _ in 0..=bricks.len() {
        let view = cache.snapshot();
        let mut needs = BTreeMap::new();
        let mut totals = [0usize; 4];
        for j in -16..16 {
            for k in -16..16 {
                let (from, dir) = if cave {
                    (
                        [16., 4., 4.],
                        [1., (j as f32 + 0.5) / 8., (k as f32 + 0.5) / 8.],
                    )
                } else {
                    (
                        [-1., 4. + (j as f32 + 0.5) / 8., 4. + (k as f32 + 0.5) / 8.],
                        [1., 0., 0.],
                    )
                };
                let r = view.ray(from, dir, 0., 40.);
                if let Some(f) = r.feedback {
                    needs.insert(f.address, f);
                }
                totals[0] += 1;
                totals[1] += r.steps as usize;
                totals[2] += r.nodes as usize;
                totals[3] += usize::from(r.hit.is_some());
            }
        }
        if needs.is_empty() {
            [calls, steps, visits, hits] = totals;
            break;
        }
        for f in needs.values() {
            cache.fill(&db, *f)?;
        }
    }
    assert!(calls == 1024 && hits > 0);
    let view = cache.snapshot();
    let count = bricks.len();
    let masks = cache.loaded() * 76;
    println!(
        "{name}: {count} cubes, {area:.2} m², {bytes} unique object B ({:.1} B/cube, {:.2} B/m²), {staged} staged B incl metadata. Index {} header B, {} packed node B, {masks} skip B. {} resident. {hits}/{calls} hits. {:.3} node tests, {:.3} samples/ray",
        bytes as f64 / count as f64,
        bytes as f64 / area,
        7 * count,
        view.nodes().len() * 32,
        cache.loaded(),
        visits as f64 / calls as f64,
        steps as f64 / calls as f64
    );
    Ok(())
}

fn moving(dir: &tempfile::TempDir) -> io::Result<()> {
    let db = open(dir, "strip")?;
    let origin = Address::planet(0, 20, [0; 3]).expect("face origin");
    let blank = db.rays(db.head()?, origin, [65000; 3], 1., Q)?.snapshot();
    let miss = blank.ray([0.; 3], [1., 0., 0.], 0., 1e6);
    assert_eq!((blank.nodes().len(), miss.nodes, miss.steps), (0, 0, 0));
    println!("Untouched 1,000 km: 0 cube / index B, 0 samples");
    let strip = (0..48)
        .map(|x| {
            (
                a(x, 0, 0),
                RayBrick::columns(|i, _| ColumnSample {
                    height: 4. + ((x as u32 + i) % 7) as f32,
                    water: 0.,
                    material: 1,
                })
                .encode(),
            )
        })
        .collect::<Vec<_>>();
    let (c, _) = save(&db, &strip)?;
    for speed in [0, 40, 300] {
        let mut cache = db.rays(c, a(0, 0, 0), [48, 0, 0], 1., Q)?;
        let mut full = 0;
        let mut first = 0;
        let mut complete = 0;
        let mut bytes = 0;
        let mut settled = 0;
        for frame in 0..123 {
            let start = (frame.min(120) * speed) as f32 / 60.;
            let view = cache.snapshot();
            let mut needs = BTreeMap::new();
            for x in 0..32 {
                for y in 0..16 {
                    let r = view.ray(
                        [start + x as f32 + 0.5, y as f32 + 0.5, 24.],
                        [0., 0., -1.],
                        0.,
                        30.,
                    );
                    if let Some(f) = r.feedback {
                        needs.insert(f.address, f);
                    } else {
                        let hit = r.hit.expect("resident column");
                        assert!(hit.fine_enough);
                        if frame < 120 {
                            complete += 1;
                        }
                    }
                }
            }
            if needs.is_empty() {
                if frame < 120 {
                    full += 1;
                    if first == 0 {
                        first = frame + 1;
                    }
                } else {
                    settled = frame - 119;
                    break;
                }
            }
            // Requests made in one picture are available at the next boundary.
            for f in needs.values() {
                bytes += cache.fill(&db, *f)?;
            }
        }
        assert!(settled > 0);
        println!(
            "{speed} m/s: first complete #{first}, {full}/120 complete pictures, {:.2}% fine rays, {settled} pictures to settle at stop incl arrival, {} cubes, {bytes} B",
            100. * f64::from(complete) / (120. * 512.),
            cache.loaded()
        );
    }
    Ok(())
}
fn main() -> io::Result<()> {
    let dir = tempfile::tempdir_in(".")?;
    dug(&dir, false)?;
    dug(&dir, true)?;
    moving(&dir)
}
