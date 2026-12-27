//! Standalone measurement. Use the scratch package described in MEASUREMENTS.md.
//! Each method has a single full-sized array. Verify results outside the timer.
use bytemuck::{cast_slice, cast_slice_mut};
use std::{
    collections::BTreeSet,
    fs::File,
    hint::black_box,
    io::{Read, Seek, SeekFrom, Write},
    sync::Arc,
    time::Instant,
};
use zarrs::{
    array::{ArrayBuilder, ArraySubset, data_type},
    filesystem::FilesystemStore,
    storage::storage_adapter::performance_metrics::PerformanceMetricsStorageAdapter,
};
type Error = Box<dyn std::error::Error>;
fn interleave(x: usize, y: usize) -> usize {
    let mut m = 0;
    for b in 0..6 {
        m |= ((x >> b) & 1) << (2 * b);
        m |= ((y >> b) & 1) << (2 * b + 1);
    }
    m
}
// Rank a non-origin sample after the next coarser prefix.
fn hz(mut m: usize, mut n: usize) -> usize {
    while n > 0 && m.is_multiple_of(4) {
        n /= 4;
        m /= 4;
    }
    n + 3 * (m / 4) + m % 4 - 1
}
fn pos(n: usize, x: usize, y: usize) -> usize {
    let tile = (y / 64) * (n / 64) + x / 64;
    let m = interleave(x, y);
    if m == 0 {
        tile
    } else {
        hz(tile * 4096 + m, n * n / 4)
    }
}
fn pair(a: i32, b: i32) -> (i32, i32) {
    let d = b - a;
    (a + (d >> 1), d)
}
fn unpair(m: i32, d: i32) -> (i32, i32) {
    let a = m - (d >> 1);
    (a, a + d)
}
// Six reversible levels. Each 2 by 2 group overwrites its own four slots.
fn transform(v: &mut [i32], tiles: usize, up: bool) {
    for pass in 0..6 {
        let p = if up { pass } else { 5 - pass };
        let base = tiles << (2 * p);
        if base >= v.len() {
            continue;
        }
        for i in 0..base {
            let j = base + 3 * i;
            let k = if i % (1 << (2 * p)) == 0 {
                i >> (2 * p)
            } else {
                hz(i, base / 4)
            };
            let (a, b, c, d) = (v[k], v[j], v[j + 1], v[j + 2]);
            let q = if up {
                let (ab, cd) = unpair(a, c);
                let (a, b) = unpair(ab, b);
                let (c, d) = unpair(cd, d);
                [a, b, c, d]
            } else {
                let (ab, b) = pair(a, b);
                let (cd, d) = pair(c, d);
                let (a, c) = pair(ab, cd);
                [a, b, c, d]
            };
            v[k] = q[0];
            v[j..j + 3].copy_from_slice(&q[1..]);
        }
    }
}
fn main() -> Result<(), Error> {
    for km in [1usize, 10, 100] {
        let n = km * 64;
        let dir = tempfile::tempdir_in(".")?;
        let path = dir.path().join("plain");
        let shard = n.min(640);
        let store = Arc::new(PerformanceMetricsStorageAdapter::new(Arc::new(
            FilesystemStore::new(dir.path().join("zarr"))?,
        )));
        let array = ArrayBuilder::new(
            vec![n as u64; 2],
            vec![shard as u64; 2],
            data_type::int32(),
            0i32,
        )
        .subchunk_shape(vec![64, 64])
        .build(store.clone(), "/q")?;
        array.store_metadata()?;
        let mut plain = Vec::with_capacity(n * n);
        let mut h = vec![0i32; n * n];
        for y in 0..n {
            for x in 0..n {
                let v = ((x * 391 + y * 67 + x * y) % 997) as i32 - 475;
                plain.push(v);
                h[pos(n, x, y)] = v;
            }
        }
        let mut raw = File::create_new(&path)?;
        raw.write_all(cast_slice(&plain))?;
        raw.sync_data()?;
        array.store_array_subset(&array.subset_all(), plain.as_slice())?;
        let mut indexed = File::create_new(dir.path().join("hz"))?;
        indexed.write_all(cast_slice(&h))?;
        indexed.sync_data()?;
        transform(&mut h, km * km, false);
        let mut haar = File::create_new(dir.path().join("lift"))?;
        haar.write_all(cast_slice(&h))?;
        haar.sync_data()?;
        drop(h);
        drop(plain);
        let mapped = mmap_guard::map_file(&path)?;
        let m: &[i32] = cast_slice(&mapped);
        for step in [1, 4, 16, 64] {
            let w = n / step;
            let mut out = vec![0i32; w * w];
            let mut times = [[0.; 5]; 4];
            let mut pages = [0usize; 4];
            let mut bytes = [0usize; 4];
            for round in 0..6 {
                for a in 0..4 {
                    let method = (a + round) % 4;
                    store.reset();
                    let t = Instant::now();
                    match method {
                        0 => {
                            for (y, row) in out.chunks_exact_mut(w).enumerate() {
                                let from = y * n * step;
                                if step == 1 {
                                    row.copy_from_slice(&m[from..from + n]);
                                } else {
                                    for (x, v) in row.iter_mut().enumerate() {
                                        *v = m[from + x * step];
                                    }
                                }
                            }
                        }
                        1 => {
                            for y in (0..n).step_by(shard) {
                                for x in (0..n).step_by(shard) {
                                    let region = ArraySubset::new_with_ranges(&[
                                        y as u64..(y + shard) as u64,
                                        x as u64..(x + shard) as u64,
                                    ]);
                                    let scratch =
                                        array.retrieve_array_subset::<Vec<i32>>(&region)?;
                                    for j in (0..shard).step_by(step) {
                                        let off = (y + j) / step * w + x / step;
                                        for i in (0..shard).step_by(step) {
                                            out[off + i / step] = scratch[j * shard + i];
                                        }
                                    }
                                }
                            }
                        }
                        _ => {
                            let f = if method == 2 { &mut indexed } else { &mut haar };
                            f.rewind()?;
                            f.read_exact(cast_slice_mut(&mut out))?;
                            if method == 3 {
                                transform(&mut out, km * km, true);
                            }
                        }
                    }
                    black_box(&out);
                    if round > 0 {
                        times[method][round - 1] = t.elapsed().as_secs_f64() * 1e6;
                    }
                    if round == 0 {
                        let mut touched = BTreeSet::new();
                        let mut max_error = 0;
                        for y in (0..n).step_by(step) {
                            for x in (0..n).step_by(step) {
                                let ref_v = m[y * n + x];
                                let dst = if method < 2 {
                                    y / step * w + x / step
                                } else {
                                    pos(n, x, y)
                                };
                                if method == 0 {
                                    touched.insert((y * n + x) / 1024);
                                }
                                if method < 3 || step == 1 {
                                    assert_eq!(out[dst], ref_v);
                                } else {
                                    let sum: i64 = (y..y + step)
                                        .map(|j| {
                                            m[j * n + x..j * n + x + step]
                                                .iter()
                                                .map(|v| *v as i64)
                                                .sum::<i64>()
                                        })
                                        .sum();
                                    max_error = max_error
                                        .max((sum / (step * step) as i64 - out[dst] as i64).abs());
                                }
                            }
                        }
                        assert!(max_error <= 2 * step.ilog2() as i64);
                        bytes[method] = if method == 1 {
                            store.bytes_read()
                        } else {
                            out.len() * 4
                        };
                        pages[method] = match method {
                            0 => touched.len(),
                            1 => {
                                let shards = (n / shard).pow(2);
                                shards * (bytes[1] / shards).div_ceil(4096)
                            }
                            _ => bytes[method].div_ceil(4096),
                        };
                    }
                }
            }
            for (i, mut v) in times.into_iter().enumerate() {
                v.sort_by(f64::total_cmp);
                println!(
                    "{km} {step} {} {} {} {:.2} {:.2} {:.2}",
                    ["mmap", "zarr", "hz", "haar"][i],
                    bytes[i],
                    pages[i],
                    v[2],
                    v[0],
                    v[4]
                );
            }
        }
        // A 4 by 4 edit inside the first block. For lifting, decode just
        // the affected paths, then update shared ancestors bottom up.
        drop(mapped);
        for (j, f) in [&mut raw, &mut indexed, &mut haar].into_iter().enumerate() {
            let mut times = [0.; 5];
            let (mut num, mut reads, mut writes) = (0, 0, 0);
            for round in 0..6 {
                let t = Instant::now();
                reads = 0;
                let mut touched = BTreeSet::new();
                let mut changes = std::collections::BTreeMap::new();
                for y in 20..24 {
                    for x in 20..24 {
                        let at = if j == 0 { y * n + x } else { pos(n, x, y) };
                        let value = round as i32 * 100 + 1;
                        if j < 2 {
                            changes.insert(at, value);
                        } else {
                            let mut old = |k: usize| -> std::io::Result<i32> {
                                if let Some(v) = changes.get(&k) {
                                    return Ok(*v);
                                }
                                let mut bytes = [0; 4];
                                f.seek(SeekFrom::Start(k as u64 * 4))?;
                                f.read_exact(&mut bytes)?;
                                reads += 4;
                                Ok(i32::from_ne_bytes(bytes))
                            };
                            let mut nodes = Vec::new();
                            let mut v = old(0)?;
                            for p in (0..6).rev() {
                                let mask = !(2usize.pow(p + 1) - 1);
                                let b = pos(n, (x & mask) + (1 << p), y & mask);
                                let (ab, cd) = unpair(v, old(b + 1)?);
                                let (a, q) = unpair(ab, old(b)?);
                                let (c, d) = unpair(cd, old(b + 2)?);
                                let o = ((x >> p) & 1) + 2 * ((y >> p) & 1);
                                let children = [a, q, c, d];
                                nodes.push((children, b, o));
                                v = children[o];
                            }
                            v = value;
                            for (mut children, b, o) in nodes.into_iter().rev() {
                                children[o] = v;
                                let (ab, b1) = pair(children[0], children[1]);
                                let (cd, d) = pair(children[2], children[3]);
                                let (a, c) = pair(ab, cd);
                                changes.insert(b, b1);
                                changes.insert(b + 1, c);
                                changes.insert(b + 2, d);
                                v = a;
                            }
                            changes.insert(0, v);
                        }
                    }
                }
                writes = changes.len() * 4;
                for (k, v) in changes {
                    touched.insert(k / 1024);
                    f.seek(SeekFrom::Start((k * 4) as u64))?;
                    f.write_all(&v.to_ne_bytes())?;
                }
                f.sync_data()?;
                if round > 0 {
                    times[round - 1] = t.elapsed().as_secs_f64() * 1e6;
                }
                num = touched.len();
            }
            if j < 2 {
                for y in 20..24 {
                    for x in 20..24 {
                        let at = if j == 0 { y * n + x } else { pos(n, x, y) };
                        f.seek(SeekFrom::Start((at * 4) as u64))?;
                        let mut v = [0u8; 4];
                        f.read_exact(&mut v)?;
                        assert_eq!(i32::from_ne_bytes(v), 501);
                    }
                }
            }
            times.sort_by(f64::total_cmp);
            println!(
                "wheel {km} {j} {num} {:.1} {:.1} {:.1} {reads} {writes}",
                times[2], times[0], times[4]
            );
        }
        let mut z = [0.; 5];
        let region = ArraySubset::new_with_ranges(&[20..24, 20..24]);
        for round in 0..6 {
            store.reset();
            let t = Instant::now();
            array.store_array_subset(&region, &[round as i32 * 100 + 1; 16])?;
            if round > 0 {
                z[round - 1] = t.elapsed().as_secs_f64() * 1e6;
            }
        }
        z.sort_by(f64::total_cmp);
        println!(
            "wheel {km} zarr {} {} {:.1} {:.1} {:.1}",
            store.bytes_read(),
            store.bytes_written(),
            z[2],
            z[0],
            z[4]
        );
        assert_eq!(array.retrieve_array_subset::<Vec<i32>>(&region)?, [501; 16]);
        let mut back = vec![0i32; n * n];
        haar.rewind()?;
        haar.read_exact(cast_slice_mut(&mut back))?;
        transform(&mut back, km * km, true);
        for y in 0..n {
            for x in 0..n {
                let v = if (20..24).contains(&x) && (20..24).contains(&y) {
                    501
                } else {
                    ((x * 391 + y * 67 + x * y) % 997) as i32 - 475
                };
                assert_eq!(back[pos(n, x, y)], v);
            }
        }
    }
    Ok(())
}
