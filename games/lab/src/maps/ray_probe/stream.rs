//! Cold start, travel, then an unannounced jump. The tick records publication
//! order. Replay casts every pixel outside timing so that slow CPU rendering
//! cannot buy the loaders any additional wall time.
use super::world::{camera, limits, picture, surface};
use oxel_chunks::{
    Loader,
    horizon::{FALLBACK, Horizon},
    surface::{Page, Pages},
    travel::{Motion, Travel},
};
use oxel_chunks_render::{Publisher, SurfaceBuffer, limits as timing};
use oxel_ground::CELL;
use std::{
    fs::File,
    io::{self, BufWriter, Read, Seek, SeekFrom, Write},
    path::Path,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

const W: usize = 96;
const H: usize = 54;
const PICTURES: usize = 120;
const SLOTS: usize = 2048;
const WORKERS: usize = 6;
const BATCH: usize = 32;
const POOL: usize = WORKERS * 2;

fn lake(ij: [i128; 2]) -> (f32, bool) {
    surface(ij, None)
}

#[derive(Clone, Copy)]
struct Pose {
    motion: Motion,
    z: f32,
}
fn pose(frame: usize, speed: usize) -> Pose {
    let t = frame as f32 / 60.;
    let x = (CELL / 2.) as f32 + t * speed as f32;
    let z = lake([(f64::from(x) / CELL).floor() as i128, -50]).0 + 1.65;
    let motion = Motion {
        eye: [x, (-49.5 * CELL) as f32],
        velocity: [speed as f32, 0.],
        yaw: 0.12 * (2. * t).sin(),
        turn: 0.24 * (2. * t).cos(),
        half_fov_tan: 0.8,
        ahead_s: 0.4,
    };
    Pose { motion, z }
}
impl Pose {
    fn camera(self) -> oxel_chunks_render::camera::Camera {
        let [x, y] = self.motion.eye;
        camera(W, [x, y, self.z], self.motion.yaw)
    }
}

#[derive(Clone)]
struct Region {
    view: Horizon,
    strides: Vec<u8>,
}
impl Region {
    fn new(anchor: [i128; 2]) -> Self {
        // The same directory covers any eye in the corridor, including a
        // sudden jump. No future eye positions are passed to the planner.
        let low = [0., -7., -10.];
        let high = [601., -6., 120.];
        let view = Horizon::cover(
            anchor,
            CELL as f32,
            22,
            [low, high],
            1.6 / W as f32,
            |a, b| limits(a, b, false),
            |a, b| {
                let depth = b[1] - low[1];
                depth > 0.
                    && a[1] - high[1] < 400_000.
                    && a[0] - high[0] < 1.05 * depth
                    && b[0] - low[0] > -1.05 * depth
            },
        );
        // Ring spacing in fine cells. A tile holds at least its origin.
        // Beyond the last ring retain 4 x 4 samples per more distant leaf.
        let strides = view
            .tiles()
            .iter()
            .map(|tile| {
                let near = [0, 1].map(|k| {
                    let a = (tile.first[k] - anchor[k]) as f32 * CELL as f32;
                    let b = a + 16. * tile.step as f32 * CELL as f32;
                    (a - high[k]).max(low[k] - b).max(0.)
                });
                let distance = near[0].hypot(near[1]);
                let step = if distance < 96. {
                    16
                } else if distance < 192. {
                    32
                } else {
                    64.max(tile.step * 4)
                };
                (step / tile.step).clamp(1, 16) as u8
            })
            .collect();
        Self { view, strides }
    }
    fn pinned(&self, id: usize) -> usize {
        (16 / usize::from(self.strides[id])).pow(2)
    }
    fn read(&self, file: &mut File, id: usize, first: usize, out: &mut [u32]) -> io::Result<()> {
        if id.is_multiple_of(2) {
            let start = id / 2 * size_of::<Page>() + first * 4;
            file.seek(SeekFrom::Start(start as u64))?;
            file.read_exact(bytemuck::cast_slice_mut(out))
        } else {
            self.view.tiles()[id].band(first, out, lake);
            Ok(())
        }
    }
    fn base(&self, path: &Path) -> io::Result<Pages> {
        let mut file = File::open(path)?;
        Pages::with_prefixes(SLOTS, &self.strides, |id, out| {
            self.read(&mut file, id, 0, out)
        })
    }
}

#[derive(Clone, Copy)]
struct Batch {
    ids: [usize; BATCH],
    len: usize,
}
impl Batch {
    fn new(requests: &[(u32, usize)]) -> Self {
        let mut ids = [0; BATCH];
        for (dst, &(_, id)) in ids.iter_mut().zip(requests) {
            *dst = id;
        }
        // Nearby leaves share a run of file offsets and generator inputs.
        ids[..requests.len()].sort_unstable();
        Self {
            ids,
            len: requests.len(),
        }
    }
    fn ids(&self) -> &[usize] {
        &self.ids[..self.len]
    }
}

fn batch_loader(
    region: Arc<Region>,
    path: &Path,
    delay: Duration,
    interest: oxel_chunks::travel::Interest,
) -> io::Result<Loader<Batch, [Page; BATCH], io::Result<u32>>> {
    let path = path.to_owned();
    Loader::new(
        WORKERS,
        POOL,
        || [[0; 256]; BATCH],
        move |job: &Batch, out: &mut [Page; BATCH]| {
            let mut mask = 0u32;
            for (i, &id) in job.ids().iter().enumerate() {
                if interest.wanted(id) {
                    mask |= 1 << i;
                }
            }
            if mask == 0 {
                return Ok(0);
            }
            thread::sleep(delay);
            let mut file = File::open(&path)?;
            for (i, &id) in job.ids().iter().enumerate() {
                if mask & (1 << i) == 0 || !interest.wanted(id) {
                    mask &= !(1 << i);
                    continue;
                }
                let n = region.pinned(id);
                region.read(&mut file, id, n, &mut out[i][..256 - n])?;
            }
            Ok(mask)
        },
    )
}

#[derive(Default)]
struct Quality {
    rays: usize,
    sky: usize,
    unknown: usize,
    exact: usize,
    within: usize,
    path_coarse: usize,
    largest: f32,
    steps: [usize; 24],
}
impl Quality {
    fn picture(&mut self, p: Pose, region: &Region, pages: &Pages, check: Option<&[[u32; 8]]>) {
        let cam = p.camera();
        for i in 0..W * H {
            let mut wanted = 0;
            let r = cam.ray(i, W, H);
            let hit = region
                .view
                .visit_steps(pages, r, |_, step, _| wanted = step);
            self.rays += 1;
            if let Some(gpu) = check {
                assert_eq!(
                    (&hit[..4], &hit[5..7]),
                    (&gpu[i][..4], &gpu[i][5..7]),
                    "pixel {i}"
                );
            }
            if hit[6] != 0 {
                if hit[6] & FALLBACK == 0 {
                    self.unknown += 1;
                    continue;
                }
                self.path_coarse += 1;
            }
            if hit[0] == 0 {
                self.sky += 1;
                continue;
            }
            let step = hit[5];
            self.steps[step.ilog2() as usize] += 1;
            self.exact += usize::from(step == wanted);
            self.within += usize::from(step <= 4 * wanted);
            let distance = f32::from_bits(hit[4]);
            let pixels = step as f32 * CELL as f32 / (cam.cone * distance);
            self.largest = self.largest.max(pixels);
        }
    }
    fn print(&self, label: &str) {
        let hits = self.steps.iter().sum::<usize>();
        assert_eq!(hits + self.sky + self.unknown, self.rays);
        assert_eq!(self.unknown, 0);
        assert!(hits > 0);
        println!(
            "{label} {} rays {} sky {} unknown {} path-coarse {:.4}% exact {:.4}% within-two {:.3} px steps {:?}",
            self.rays,
            self.sky,
            self.unknown,
            self.path_coarse,
            100. * self.exact as f64 / hits as f64,
            100. * self.within as f64 / hits as f64,
            self.largest,
            self.steps
        );
    }
}

fn drive(
    region: &Arc<Region>,
    path: &Path,
    speed: usize,
    delay: u64,
    quota: usize,
) -> io::Result<()> {
    let track = std::array::from_fn::<_, PICTURES, _>(|i| pose(i, speed));
    let wait = Duration::from_millis(delay);
    let cold = Instant::now();
    // A new chart is published as a unit once its first band is ready.
    let mut pages = thread::scope(|scope| {
        scope
            .spawn(|| {
                thread::sleep(wait);
                region.base(path)
            })
            .join()
            .expect("base worker")
    })?;
    let prepared = cold.elapsed();
    // Worker geometry stays immutable. The presentation index records
    // the tightest known envelope, including after detail eviction.
    let mut live = region.as_ref().clone();
    live.view.tighten(&pages);
    let mut changed = Vec::with_capacity(quota * 21);
    let mut gpu = SurfaceBuffer::for_pages(&live.view, &pages)?;
    let mut plan = Travel::new(&region.view);
    let mut loader = batch_loader(region.clone(), path, wait, plan.interest())?;
    let base_start = Instant::now();
    let pinned = gpu.upload(&mut pages);
    assert_eq!(pinned, pages.pinned_bytes());
    gpu.wait()?;
    let base_time = base_start.elapsed();
    // One staging packet changes hands. With no free packet the tick
    // can still cancel stale work, but cannot queue a second transfer.
    let gpu = Arc::new(gpu);
    let mut packet = Some(Box::new(gpu.publisher(quota)?));
    let (send, receive) = std::sync::mpsc::sync_channel::<(usize, Box<Publisher>)>(1);
    let (complete, ready) = std::sync::mpsc::sync_channel(1);
    let render = gpu.clone();
    let thread = thread::spawn(move || -> io::Result<()> {
        for (i, packet) in receive {
            let start = Instant::now();
            packet.submit();
            let submitted = start.elapsed();
            render.wait()?;
            let drained = start.elapsed();
            if complete.try_send((i, packet, submitted, drained)).is_err() {
                break;
            }
        }
        Ok(())
    });
    let mut visible = 0;
    let mut shown = [0; PICTURES];
    let mut blocked = 0;

    let mut current = None;
    let mut cursor = 0;
    let mut scheduled = 0;
    let (mut stale, mut expired, mut refused) = (0, 0, 0);
    let mut sources = [0; 2];
    let mut installs = Vec::with_capacity(PICTURES * quota);
    let mut records = [0usize; PICTURES];
    let mut cpu = [Duration::ZERO; PICTURES];
    let mut uploads = cpu;
    let mut drains = cpu;
    let mut bytes = [0usize; PICTURES];

    let start = Instant::now();
    for (frame, p) in track.iter().enumerate() {
        let target = Duration::from_secs_f64(frame as f64 / 60.);
        thread::sleep(target.saturating_sub(start.elapsed()));
        let now = Instant::now();
        if let Ok((i, returned, submit, drain)) = ready.try_recv() {
            uploads[i] = submit;
            drains[i] = drain;
            packet = Some(returned);
            visible = i + 1;
        }
        shown[frame] = visible;
        blocked += usize::from(packet.is_none());
        let order = plan.plan(&mut pages, p.motion, POOL * BATCH);
        let mut jobs = [Batch {
            ids: [0; BATCH],
            len: 0,
        }; POOL];
        let mut n = 0;
        for requests in order.chunks(BATCH) {
            if now.elapsed() >= timing::CPU * 3 / 5 {
                break;
            }
            let job = Batch::new(requests);
            if loader.try_submit(job).is_err() {
                break;
            }
            jobs[n] = job;
            n += 1;
        }
        for job in &jobs[..n] {
            plan.submitted(job.ids());
            scheduled += job.len;
        }
        let mut accepted = 0;
        changed.clear();
        // Reserve a fixed handoff allowance plus packing time proportional
        // to the accepted pages. A lightly filled packet leaves more time
        // for the next completion when planning ran long.
        while packet.is_some()
            && accepted < quota
            && now.elapsed() + Duration::from_nanos(100_000 + 500 * accepted as u64) < timing::CPU
        {
            if current.is_none() {
                current = loader.poll();
                cursor = 0;
            }
            let Some(done) = current.as_ref() else { break };
            let mask = *done
                .result
                .as_ref()
                .map_err(|e| io::Error::new(e.kind(), e.to_string()))?;
            let id = done.request.ids[cursor];
            let wanted = plan.completed(id);
            if mask & (1 << cursor) == 0 {
                stale += 1;
            } else if !wanted {
                expired += 1;
            } else {
                let len = 256 - pages.prefix_len(id as u32);
                if pages
                    .install_detail(id as u32, &done.page[cursor][..len])
                    .is_some()
                {
                    live.view
                        .tighten_page(&pages, id as u32, |i| changed.push(i));
                    installs.push(id);
                    accepted += 1;
                    sources[id % 2] += 1;
                } else {
                    refused += 1;
                }
            }
            cursor += 1;
            if cursor == done.request.len {
                current = None;
            }
        }
        records[frame] = installs.len();
        if accepted > 0 {
            let mut outgoing = packet.take().expect("one packet");
            bytes[frame] = outgoing.stage_with_bounds(&mut pages, &live.view, &mut changed);
            send.try_send((frame, outgoing))
                .expect("only one packet in flight");
        }
        cpu[frame] = now.elapsed();
    }
    let elapsed = start.elapsed();
    drop(send);
    thread.join().expect("publication worker")?;
    if packet.is_none() {
        let (i, _, submit, drain) = ready.recv().expect("last publication");
        uploads[i] = submit;
        drains[i] = drain;
    }
    let jump = pose(119, if speed == 300 { 0 } else { 300 });
    let image = gpu.camera(&jump.camera(), W, H, 0)?;
    let mut jumped = Quality::default();
    jumped.picture(jump, &live, &pages, Some(&image.results));
    let last = gpu.camera(&track[PICTURES - 1].camera(), W, H, 0)?;
    if delay == 30 {
        picture(&format!("Lake-{speed}"), W, &last.results);
        picture(&format!("Jump-from-{speed}"), W, &image.results);
    }
    let evicted = pages.evictions();
    drop(current);
    drop(loader);
    let mut replay = region.base(path)?;
    let mut past = region.as_ref().clone();
    past.view.tighten(&replay);
    let mut disk = File::open(path)?;
    let mut plan = Travel::new(&region.view);
    let mut cold_q = Quality::default();
    let mut warm = Quality::default();
    // Replay the exact eviction decisions at the original poses. A
    // picture can use only the packets acknowledged before its tick.
    let mut applied = 0;
    for (i, end) in shown.into_iter().chain([PICTURES]).enumerate() {
        for frame in applied..end {
            let first = if frame == 0 { 0 } else { records[frame - 1] };
            if first == records[frame] {
                continue;
            }
            plan.plan(&mut replay, track[frame].motion, 0);
            for &id in &installs[first..records[frame]] {
                let mut band = [0; 256];
                let start = region.pinned(id);
                let out = &mut band[..256 - start];
                region.read(&mut disk, id, start, out)?;
                replay
                    .install_detail(id as u32, out)
                    .expect("same eviction order");
                past.view.tighten_page(&replay, id as u32, |_| {});
            }
        }
        applied = end;
        if i < PICTURES {
            let q = if i < 60 { &mut cold_q } else { &mut warm };
            q.picture(track[i], &past, &replay, None);
        } else {
            Quality::default().picture(track[PICTURES - 1], &past, &replay, Some(&last.results));
        }
    }
    assert_eq!(pages.words(), replay.words());
    assert_eq!(live.view.nodes(), past.view.nodes());
    assert!(sources.iter().all(|&n| n > 0));
    let ms = |d: Duration| d.as_secs_f64() * 1000.;
    let total = bytes.iter().sum::<usize>();
    let zero = bytes.iter().filter(|&&x| x == 0).count();
    let over_cpu = cpu.iter().filter(|&&d| d > timing::CPU).count();
    let over_upload = uploads.iter().filter(|&&d| d > timing::UPLOAD).count();
    let over_tick = cpu
        .iter()
        .filter(|&&d| d > Duration::from_millis(1))
        .count();
    let over_drain = drains.iter().filter(|&&d| d > timing::UPLOAD).count();
    drains.sort_unstable();
    bytes.sort_unstable();
    cpu.sort_unstable();
    uploads.sort_unstable();
    let pct = |a: [Duration; PICTURES]| [60, 113, 119].map(|i| ms(a[i]));
    println!(
        "travel {speed} {delay} base {pinned} B {:.3} ms worker {:.3} ms upload, sent {scheduled} installed {:?} stale {stale} expired {expired} refused {refused} evicted {evicted} quiet {zero}, B avg/p95/max {:.1} {} {}, cpu ms {:?} upload ms {:?} over {over_cpu} {over_upload} {over_tick} elapsed {:.3}",
        ms(prepared),
        ms(base_time),
        sources,
        total as f64 / PICTURES as f64,
        bytes[113],
        bytes[119],
        pct(cpu),
        pct(uploads),
        elapsed.as_secs_f64()
    );
    println!(
        "fence {speed} {delay} ms {:?} over {over_drain} blocked {blocked}",
        pct(drains)
    );
    cold_q.print("cold");
    warm.print("warm");
    jumped.print("jump");
    Ok(())
}

fn calibrate() -> io::Result<usize> {
    let mut observations = Vec::new();
    timing::calibrate(|trial| observations.push(trial))?;
    let software = observations[0].software;
    println!(
        "publication clock {}",
        if software {
            "software, submission only"
        } else {
            "through GPU completion"
        }
    );
    let mut quota = 0;
    for group in observations.chunk_by(|a, b| a.pages == b.pages) {
        let p95 = |mut d: Vec<Duration>| {
            d.sort_unstable();
            d[(d.len() * 95).div_ceil(100) - 1]
        };
        let cpu = p95(group.iter().map(|t| t.install).collect());
        let upload = p95(group.iter().map(|t| t.submit).collect());
        let drain = p95(group.iter().map(|t| t.drained).collect());
        let t = &group[0];
        println!(
            "limit {} {} {cpu:?} install {upload:?} submit {drain:?} drained",
            t.pages, t.bytes
        );
        // Reserve half of the CPU budget for planning and leave ten
        // percent for variation. The software run can only size host work.
        let transfer = if software { upload } else { drain };
        if cpu < timing::CPU / 2 && transfer < timing::UPLOAD * 9 / 10 {
            quota = t.pages;
        }
    }
    if quota == 0 {
        println!("budget miss: no measured batch fits, probing minimum");
        quota = 1;
    }
    println!("quota {quota}");
    Ok(quota)
}

// Time an unforeseen destination outside the chart, including the
// directory, procedural base, new buffers and completion of the transfer.
// Keep the old picture available until this worker returns a complete view.
fn cold_jump(old: &SurfaceBuffer, origin: &Region, base: &Pages, delay: u64) -> io::Result<()> {
    let anchor = [0, -8192];
    let start = Instant::now();
    let (region, pages, gpu, ready) = thread::scope(|s| {
        let worker = s.spawn(|| -> io::Result<_> {
            thread::sleep(Duration::from_millis(delay));
            let region = Region::new(anchor);
            let mut pages = Pages::with_prefixes(SLOTS, &region.strides, |id, out| {
                region.view.tiles()[id].band(0, out, lake);
                Ok(())
            })?;
            let mut gpu = old.replacement(&region.view, &pages)?;
            gpu.upload(&mut pages);
            gpu.wait()?;
            Ok((region, pages, gpu, start.elapsed()))
        });
        let previous = pose(0, 0);
        let image = old.camera(&previous.camera(), W, H, 0)?;
        let mut held = Quality::default();
        held.picture(previous, origin, base, Some(&image.results));
        assert_eq!(held.unknown, 0);
        assert!(held.sky < held.rays);
        worker.join().expect("destination worker")
    })?;
    let mut p = pose(0, 0);
    p.z = lake([anchor[0], anchor[1] - 50]).0 + 1.65;
    let image = gpu.camera(&p.camera(), W, H, 0)?;
    let mut quality = Quality::default();
    quality.picture(p, &region, &pages, Some(&image.results));
    println!(
        "destination {delay} {} B {:.3} ms ready",
        pages.pinned_bytes(),
        ready.as_secs_f64() * 1000.
    );
    if delay == 30 {
        picture("Destination", W, &image.results);
    }
    quality.print("arrival");
    Ok(())
}

#[test]
#[ignore = "paced Lake streaming and software or hardware Vulkan"]
fn moving_lake() -> io::Result<()> {
    let quota = calibrate()?;
    let region = Arc::new(Region::new([0; 2]));
    let dir = tempfile::tempdir_in(".")?;
    let path = dir.path().join("lake");
    let mut file = BufWriter::new(File::create(&path)?);
    for &tile in region.view.tiles().iter().step_by(2) {
        let mut page = [0; 256];
        tile.band(0, &mut page, lake);
        file.write_all(bytemuck::bytes_of(&page))?;
    }
    file.flush()?;
    drop(file);
    println!(
        "{W}x{H} {} tiles, {SLOTS} slots, {WORKERS} workers, {BATCH} pages per job",
        region.strides.len()
    );
    let mut base = region.base(&path)?;
    let mut old = SurfaceBuffer::for_pages(&region.view, &base)?;
    assert_eq!(old.upload(&mut base), base.pinned_bytes());
    old.wait()?;
    for delay in [2, 8, 30] {
        cold_jump(&old, &region, &base, delay)?;
    }
    for speed in [0, 40, 300] {
        for delay in [2, 8, 30] {
            drive(&region, &path, speed, delay, quota)?;
        }
    }
    Ok(())
}
