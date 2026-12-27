//! A cold, moving Lake view. Every missing page is deferred to another
//! picture. Nothing on the camera thread calls the generator or waits for IO.
use super::world::{camera, limits, surface};
use oxel_chunks::{
    Loader,
    horizon::{Horizon, Tile},
    surface::{Page, Pages},
};
use oxel_chunks_render::SurfaceBuffer;
use oxel_ground::CELL;
use std::{
    fs::File,
    io::{self, BufWriter, Read, Seek, SeekFrom, Write},
    path::Path,
    sync::mpsc::sync_channel,
    thread,
    time::{Duration, Instant},
};

const PICTURES: usize = 120;
const W: usize = 96;
const H: usize = 54;
const SLOTS: usize = 512;
const BUDGET: usize = 24;
const WORKERS: usize = 6;

fn lake(tile: Tile) -> Page {
    tile.generate(|ij| surface(ij, None))
}

fn eye(frame: usize, speed: usize) -> [f32; 3] {
    let x = CELL / 2. + (frame * speed) as f64 / 60.;
    let z = surface([(x / CELL).floor() as i128, -50], None).0;
    [x as f32, (-49.5 * CELL) as f32, z + 1.65]
}

#[test]
#[ignore = "paced streaming experiment with worker delays and real files"]
fn moving_lake() -> io::Result<()> {
    let eyes = [0, 40, 300].map(|speed| std::array::from_fn::<_, PICTURES, _>(|f| eye(f, speed)));
    let mut low = eyes[0][0];
    let mut high = low;
    for p in eyes.iter().flatten() {
        for k in 0..3 {
            low[k] = low[k].min(p[k]);
            high[k] = high[k].max(p[k]);
        }
    }
    let view = Horizon::cover(
        [0; 2],
        CELL as f32,
        22,
        [low, high],
        1.6 / W as f32,
        |a, b| limits(a, b, false),
        |a, b| {
            let depth = b[1] - low[1];
            depth > 0.
                && a[1] - high[1] < 400_000.
                && a[0] - high[0] < 0.8 * depth
                && b[0] - low[0] > -0.8 * depth
        },
    );
    // Materialise alternate pages once before the clock starts. The other
    // half exist only in the generator. File reads may hit the OS cache.
    let dir = tempfile::tempdir_in(".")?;
    let path = dir.path().join("lake");
    let mut file = BufWriter::new(File::create(&path)?);
    for &tile in view.tiles().iter().step_by(2) {
        file.write_all(bytemuck::bytes_of(&lake(tile)))?;
    }
    file.flush()?;
    drop(file);
    println!(
        "{W}x{H} Lake, {} tiles, {SLOTS} slots, {WORKERS} workers, {BUDGET} requests and completions per picture at 60 Hz, {PICTURES} pictures from cold",
        view.tiles().len()
    );
    for (speed, track) in [0, 40, 300].into_iter().zip(eyes) {
        for delay in [2, 8, 30] {
            drive(&path, &view, &track, speed, delay)?;
        }
    }
    Ok(())
}

fn drive(
    path: &Path,
    view: &Horizon,
    track: &[[f32; 3]; PICTURES],
    speed: usize,
    delay: u64,
) -> io::Result<()> {
    let mut gpu = SurfaceBuffer::for_view(view, SLOTS)?;
    let ids = view.tiles().len();
    let mut pages = Pages::with_limit(SLOTS, ids);
    let path = path.to_owned();
    let (tx, receipts) = sync_channel(PICTURES * BUDGET);
    let mut loader = Loader::new(
        WORKERS,
        BUDGET,
        || [0; 256],
        move |&(id, tile, sent): &(usize, Tile, Instant), page: &mut Page| {
            thread::sleep(Duration::from_millis(delay));
            let result = if id.is_multiple_of(2) {
                File::open(&path).and_then(|mut f| {
                    f.seek(SeekFrom::Start((id / 2 * size_of::<Page>()) as u64))?;
                    f.read_exact(bytemuck::bytes_of_mut(page))
                })
            } else {
                *page = lake(tile);
                Ok(())
            };
            tx.try_send((id, sent.elapsed(), result.is_ok()))
                .expect("one receipt per job");
            result
        },
    )?;
    let mut pending = vec![false; ids];
    let mut pinned = vec![false; ids];
    let mut counts = vec![0usize; ids];
    let mut requests = Vec::with_capacity(ids);
    let mut times = [Duration::ZERO; PICTURES];
    let mut uploads = times;
    let mut bytes = [0usize; PICTURES];
    let mut rays = vec![[0.; 8]; W * H];
    let (mut submitted, mut installed, mut no_slot) = (0, 0, 0);
    let (mut unresolved, mut first_full, mut hits) = (0, None, 0);
    let start = Instant::now();
    for (frame, &p) in track.iter().enumerate() {
        let target = Duration::from_secs_f64(frame as f64 / 60.);
        thread::sleep(target.saturating_sub(start.elapsed()));
        let now = Instant::now();
        pages.begin();
        for (id, used) in pinned.iter_mut().enumerate() {
            if std::mem::take(used) {
                pages.touch(id as u32);
            }
        }
        for _ in 0..BUDGET {
            let Some(done) = loader.poll() else { break };
            done.result?;
            let id = done.request.0;
            pending[id] = false;
            if pages.install(id as u32, &done.page).is_some() {
                installed += 1;
            } else {
                no_slot += 1;
            }
        }
        let upload = Instant::now();
        bytes[frame] = gpu.upload(&mut pages);
        uploads[frame] = upload.elapsed();
        assert!(bytes[frame] <= BUDGET * 1032);
        let mut missing = 0;
        for (i, r) in rays.iter_mut().enumerate() {
            *r = camera(i, W, H, p);
            let out = view.visit(&pages, *r, |id| pinned[id as usize] = true);
            hits += usize::from(out[0] != 0);
            if out[6] != 0 {
                missing += 1;
                let id = (out[6] - 1) as usize;
                if counts[id] == 0 && !pending[id] {
                    requests.push(id);
                }
                counts[id] += 1;
            }
        }
        unresolved += missing;
        if missing == 0 {
            first_full.get_or_insert(frame + 1);
        }
        requests.sort_unstable_by_key(|&id| (std::cmp::Reverse(counts[id]), id));
        for &id in requests.iter().take(BUDGET) {
            if loader
                .try_submit((id, view.tiles()[id], Instant::now()))
                .is_err()
            {
                break;
            }
            pending[id] = true;
            submitted += 1;
        }
        counts.fill(0);
        requests.clear();
        times[frame] = now.elapsed();
    }
    let elapsed = start.elapsed();
    // Verify the final picture on the persistent card allocation, off the clock.
    let run = gpu.first_hit(&rays, 0)?;
    for (r, g) in rays.into_iter().zip(run.results) {
        let cpu = view.walk(&pages, r);
        assert_eq!((&g[..4], &g[5..7]), (&cpu[..4], &cpu[5..7]));
    }
    drop(loader);
    let mut completed = [0; 2];
    let mut lag = Duration::ZERO;
    for (id, wait, ok) in receipts {
        assert!(ok);
        completed[id % 2] += 1;
        lag += wait;
    }
    let [disk, generated] = completed;
    assert_eq!(disk + generated, submitted);
    assert!(disk > 0 && generated > 0 && hits > 0);
    assert!(unresolved >= W * H / 2);
    let total = bytes.iter().sum::<usize>();
    let quiet = bytes.iter().filter(|&&b| b == 0).count();
    assert_eq!(total, installed * 1028 + pages.evictions() * 4);
    if speed == 0
        && let Some(f) = first_full
    {
        assert!(bytes[f..].iter().all(|&b| b == 0));
    }
    times.sort_unstable();
    bytes.sort_unstable();
    uploads.sort_unstable();
    let ms = |d: Duration| d.as_secs_f64() * 1000.;
    let p95 = PICTURES * 95 / 100 - 1;
    println!(
        "{speed} m/s +{delay} ms: {hits} hits, {unresolved} unknown, complete {first_full:?}, {quiet} quiet, {disk} disk {generated} gen, {installed} installed {no_slot} refused {} evicted, worker {:.3} ms, B/picture avg/p95/max {:.1}/{}/{}, upload ms p50/p95 {:.4}/{:.4}, CPU ms p50/p95/max {:.4}/{:.4}/{:.4}, total {:.3} s",
        pages.evictions(),
        ms(lag) / submitted as f64,
        total as f64 / PICTURES as f64,
        bytes[p95],
        bytes[PICTURES - 1],
        ms(uploads[PICTURES / 2]),
        ms(uploads[p95]),
        ms(times[PICTURES / 2]),
        ms(times[p95]),
        ms(times[PICTURES - 1]),
        elapsed.as_secs_f64()
    );
    Ok(())
}
