//! Disk-backed synthetic loads. Separate the volume of a simulated hour
//! from the wall time of a burst of real 50 ms publication deadlines.
use crate::dig::{address, open};
use crate::join::{Transfer, fetch};
use crate::p95;
use anyhow::{Context, Result, ensure};
use oxel_chunks::{Band, Commit, Edit, WorldStore};
use std::fs;
use std::path::Path;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

const BAND: Band = Band {
    quantity: 2,
    step: 1,
};
const READERS: u32 = 8;
const CUBES: u32 = 1024;
const PERIOD: Duration = Duration::from_millis(50);

#[expect(
    clippy::disallowed_methods,
    reason = "wall clock for headless performance measurements"
)]
pub fn clock() -> Instant {
    Instant::now()
}

// Move one unit each visit. A fixed, balanced pair in two more cells makes
// the base band different for every cube, without sacrificing deduplication.
fn values(cube: u32, visit: u32) -> [u8; 512] {
    let mut bytes = [0; 512];
    let id = i64::from(cube + 1);
    let n = i64::from(visit);
    for (out, v) in bytes
        .as_chunks_mut::<8>()
        .0
        .iter_mut()
        .zip([id, -id, n, -n])
    {
        *out = v.to_le_bytes();
    }
    bytes
}

fn edits(bands: &[(u32, [u8; 512])]) -> Vec<Edit<'_>> {
    bands
        .iter()
        .map(|(cube, data)| Edit {
            address: address(*cube),
            band: BAND,
            values: Some(data),
        })
        .collect()
}

fn initial(store: &WorldStore, count: u32) -> Result<Commit> {
    let bands: Vec<_> = (0..count).map(|h| (h, values(h, 0))).collect();
    Ok(store.commit(store.head()?, &edits(&bands), &[])?)
}

fn join(store: &WorldStore, path: &Path, levels: u8, expected: usize) -> Result<Transfer> {
    let cache = open(path)?;
    let t = fetch(store, &cache, levels)?;
    ensure!(t.bands == expected, "unexpected coverage {t:?}");
    let root = store.head()?.root;
    for i in 0..CUBES {
        let want = store
            .read(root, address(i), BAND)?
            .context("missing host band")?;
        ensure!(
            cache.read(root, address(i), BAND)? == Some(want),
            "join changed cube {i}"
        );
    }
    println!(
        "  {} bands, {levels} tree levels per reply: {} B up, {} B down, {} request waves ({} ms at 100 ms RTT after head)",
        t.bands,
        t.up,
        t.down,
        t.rounds,
        t.rounds * 100
    );
    Ok(t)
}

pub fn hour() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("hour");
    let store = open(&path)?;
    let mut head = initial(&store, CUBES)?;
    let start = head;
    // Allow a fast scratch volume for the writer while persisting both
    // offline clients and the final checkpoint on the working filesystem.
    let saved = tempfile::tempdir_in(".")?;
    let warm = saved.path().join("warm");
    let deep = saved.path().join("deep");
    for cache in [&warm, &deep] {
        let old = open(cache)?;
        ensure!(
            fetch(&store, &old, 4)?.bands == CUBES as usize,
            "bad initial join"
        );
    }
    let before = fs::metadata(&path)?.len();
    let mut keep = Vec::new();
    let mut staged = 0;
    for second in 0..3600 {
        // Eight separate areas, cycling through 16 adjacent cubes apiece.
        let bands: Vec<_> = (0..READERS)
            .map(|player| {
                let cube = player * (CUBES / READERS) + second % 16;
                (cube, values(cube, 1 + second / 16))
            })
            .collect();
        let batch = store.prepare(head, &edits(&bands), &[])?;
        staged += batch.bytes();
        head = store.publish(batch)?;
        if second % 60 == 59 || second >= 3590 {
            keep.push(head);
        }
    }
    let mut changed = 0;
    store.walk(start.root, head.root, |_| {
        changed += 1;
        Ok(())
    })?;
    ensure!(
        changed == 128 && head.version == start.version + 3600,
        "incomplete hour"
    );
    let after = fs::metadata(&path)?.len();
    let cleared = store.collect(&keep)?;
    ensure!(
        store.at(start.version)?.is_none(),
        "unpinned start retained"
    );
    ensure!(
        store.at(keep[0].version)? == Some(keep[0]),
        "lost a minute pin"
    );
    drop(store);
    let end = fs::metadata(&path)?.len();
    println!(
        "Hour: 8 players, 3600 commits, 28800 changed bands, {changed}/{CUBES} distinct cubes. {staged} B prepared. File {before} -> {after} B, {} roots retained, {cleared} objects removed, {end} B after close",
        keep.len()
    );
    let checkpoint = saved.path().join("checkpoint");
    ensure!(fs::copy(path, &checkpoint)? == end, "short checkpoint");
    fs::File::open(&checkpoint)?.sync_all()?;
    let store = open(&checkpoint)?;
    ensure!(store.head()? == head, "head changed during collection");
    let single = join(&store, &warm, 1, changed)?;
    let batch = join(&store, &deep, 4, changed)?;
    let cold = join(&store, &saved.path().join("cold"), 4, CUBES as usize)?;
    ensure!(
        batch.rounds < single.rounds && batch.down < cold.down,
        "no join savings"
    );
    Ok(())
}

fn burst(count: u32) -> Result<()> {
    let temp = tempfile::tempdir()?;
    let store = &open(&temp.path().join("burst"))?;
    let mut head = initial(store, count)?;
    thread::scope(|scope| -> Result<()> {
        let (done, received) = mpsc::channel();
        let mut readers = Vec::new();
        for id in 0..READERS {
            let (send, receive) = mpsc::channel::<Commit>();
            readers.push(send);
            let done = done.clone();
            scope.spawn(move || {
                for head in receive {
                    let value = store.read(head.root, address(id), BAND);
                    if done.send((head.version, id, value)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(done);
        let mut times = [const { Vec::new() }; 4];
        let mut misses = 0;
        let mut due = clock();
        for visit in 1..=105 {
            let bands: Vec<_> = (0..count).map(|h| (h, values(h, visit))).collect();
            let batch = edits(&bands);
            let delay = due.saturating_duration_since(clock());
            if !delay.is_zero() {
                thread::park_timeout(delay);
            }
            let begin = clock();
            let ready = store.prepare(head, &batch, &[])?;
            let prepared = clock();
            head = store.publish(ready)?;
            let published = clock();
            for reader in &readers {
                reader.send(head)?;
            }
            let mut seen = 0_u32;
            for _ in 0..READERS {
                let (version, id, data) = received.recv_timeout(Duration::from_secs(5))?;
                ensure!(
                    version == head.version && data?.as_deref() == Some(&values(id, visit)[..]),
                    "stale reader"
                );
                seen |= 1 << id;
            }
            ensure!(seen.count_ones() == READERS, "reader did not wake");
            let end = clock();
            due += PERIOD;
            if visit <= 5 {
                due = due.max(end);
                continue;
            }
            misses += usize::from(end > due);
            for (samples, time) in times.iter_mut().zip([
                prepared - begin,
                published - prepared,
                end - published,
                end - begin,
            ]) {
                samples.push(time.as_secs_f64() * 1000.);
            }
        }
        println!(
            "{count} cubes x 512 B against 20 Hz deadlines, {misses}/100 late, 8 readers. p50 / p95 / max ms"
        );
        for (name, sample) in ["prepare", "publish", "wake + read", "total"]
            .into_iter()
            .zip(&mut times)
        {
            let tail = p95(sample);
            println!("  {name} {:.3} / {tail:.3} / {:.3}", sample[49], sample[99]);
        }
        Ok(())
    })
}

pub fn bursts() -> Result<()> {
    for n in [10, 100, 1000] {
        burst(n)?;
    }
    Ok(())
}

pub fn percent(times: &[f64], percentile: usize) -> f64 {
    let mut sorted = times.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[(times.len() * percentile).div_ceil(100) - 1]
}

/// Pace one pickup in mud against the wall clock. Only the writer sees
/// filesystem calls. The fixed edit trace keeps work identical across runs.
pub fn saves() -> Result<()> {
    use crate::save::Saves;
    use std::sync::Arc;
    for delay in [0, 50, 200, 1000, 1000, 200, 50, 0] {
        let dir = tempfile::tempdir_in(".")?;
        let path = dir.path().join("store");
        let (disk, probe) = crate::dig::instrumented(&path, Duration::from_millis(delay))?;
        let disk = Arc::new(disk);
        let mut world = oxel_ground::Domain::new_with_pickup(crate::strip::bed());
        let mut saves = Saves::new(disk.clone())?;
        probe.arm();
        let mut times = Vec::new();
        let mut last = 0;
        let mut max_lag = 0;
        let mut before = 0;
        let mut late = 0;
        let start = clock();
        for tick in 1_u32..=240 {
            let now = tick * 1000 / 60;
            let t = clock();
            world.step(1. / 60., crate::host::controls(crate::script(now)));
            if tick % 3 == 0 {
                for i in 0..READERS {
                    let cube = i * 128 + (tick / 3 - 1) % 16;
                    saves.change(now, address(cube), BAND, values(cube, tick).to_vec());
                }
                max_lag = max_lag.max(saves.tick(now));
                before = saves.durable.version;
            }
            times.push(t.elapsed().as_secs_f64() * 1e3);
            if tick % 3 == 0 {
                late += usize::from(start.elapsed() > Duration::from_millis(u64::from(now)));
            }
            let target = start + Duration::from_millis(u64::from(now));
            if let Some(wait) = target.checked_duration_since(clock()) {
                thread::sleep(wait);
            }
            last = tick;
        }
        let stopped = clock();
        let head = saves.drain()?;
        let drain = stopped.elapsed().as_secs_f64() * 1e3;
        let syncs = probe.finish();
        ensure!(syncs > 0, "no sync measured");
        drop(disk);
        let disk = open(&path)?;
        ensure!(head == disk.head()?, "drain head lost");
        for i in 0..READERS {
            for slot in 0..16 {
                let cube = i * 128 + slot;
                let end = last - (15 - slot) * 3;
                ensure!(
                    disk.read(head.root, address(cube), BAND)?.as_deref()
                        == Some(values(cube, end).as_slice()),
                    "stale final value"
                );
            }
        }
        println!(
            "sync +{delay} ms x {syncs} | step p50 {:.3} p99 {:.3} ms | {late}/80 late frames | durable {before} -> {} | oldest {max_lag} ms | stop {drain:.1} ms | verified 128 bands",
            percent(&times, 50),
            percent(&times, 99),
            head.version
        );
    }
    Ok(())
}
