//! Reuse the real drivers, terrain and solver. For the direct comparison
//! omit the listener, views, band scan and saves during the measured run.
use super::*;
use crate::{Pose, measure::clock};
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicU64, Ordering},
};

#[derive(Default)]
pub(super) struct Timing {
    pub controls: Duration,
    ground: Duration,
    coats: Duration,
    loads: Duration,
    pub network: Duration,
    pub bands: Duration,
    pub save: Duration,
    pub compare: Duration,
    packing: Arc<AtomicU64>,
    systems: BTreeMap<String, (u64, f64)>,
    times: Vec<f64>,
    poses: Vec<Vec<Pose>>,
}

impl Timing {
    // The run always starts at tick zero and uses triples. Every save
    // boundary is at the end of a triple, including the first one.
    pub fn steps(&mut self, game: &mut Game) {
        assert!(game.tick.is_multiple_of(3));
        for _ in 0..3 {
            let before = clock();
            game.guests.step(&mut game.domain);
            self.ground += before.elapsed();
            let wear = clock();
            game.guests.coats(&mut game.domain);
            self.coats += wear.elapsed();
            let load = clock();
            game.finish_step();
            self.loads += load.elapsed();
            for pass in game.domain.graph().systems() {
                let entry = self.systems.entry(pass.name).or_default();
                if entry.0 != pass.steps {
                    entry.0 = pass.steps;
                    entry.1 += pass.last_us / 1000.;
                }
            }
        }
    }

    // Time next() on the connection worker. Times from different seats
    // can overlap and must never be added to host wall time.
    pub fn reply(
        &self,
        call: Call,
        mut pages: impl ExactSizeIterator<Item = std::io::Result<Vec<u8>>> + Send + 'static,
    ) {
        let packing = self.packing.clone();
        call.pages((0..pages.len()).map(move |_| {
            let begin = clock();
            let page = pages.next().expect("known page count");
            packing.fetch_add(begin.elapsed().as_nanos() as u64, Ordering::Relaxed);
            page
        }));
    }

    pub fn batch(&mut self, elapsed: Duration, game: &Game) -> Result<()> {
        self.times.push(elapsed.as_secs_f64() * 1000. / 3.);
        let poses: Vec<_> = game
            .guests
            .view(&game.domain)
            .into_iter()
            .map(|r| r.pose)
            .collect();
        ensure!(
            game.dug[..poses.len()].iter().all(|&n| n == 20),
            "missed dig"
        );
        self.poses.push(poses);
        Ok(())
    }

    fn report(&mut self, label: &str) -> Result<()> {
        let first = self.poses.first().context("no poses")?;
        let last = self.poses.last().context("no poses")?;
        let n = first.len();
        ensure!(last.len() == n && n > 0);
        let dz: Vec<_> = last
            .iter()
            .zip(first)
            .map(|(end, start)| end.at.relative_to(start.at)[2])
            .collect();
        ensure!(dz.iter().all(|&d| d > 0.5), "stationary driver");
        self.times.sort_by(f64::total_cmp);
        let len = self.times.len();
        let ticks = (3 * len) as f64;
        let ms = |d: Duration| d.as_secs_f64() * 1000. / ticks;
        println!("{label} {n} drivers, {ticks} ticks, travel {dz:.2?} m");
        println!(
            "  ms/tick median {:.3} p95 {:.3} mean {:.3}, late {}/{len}",
            self.times[len / 2],
            self.times[(95 * len).div_ceil(100) - 1],
            self.times.iter().sum::<f64>() / len as f64,
            self.times.iter().filter(|&&t| t > 50. / 3.).count()
        );
        println!(
            "  mean controls {:.3} domain {:.3} coats {:.3} loads {:.3} bands {:.3} checkpoint {:.3} views {:.3} worker packing {:.3}",
            ms(self.controls),
            ms(self.ground),
            ms(self.coats),
            ms(self.loads),
            ms(self.bands),
            ms(self.save),
            ms(self.compare),
            ms(Duration::from_nanos(self.packing.load(Ordering::Relaxed)))
        );
        if !self.network.is_zero() {
            println!(
                "  waiting for next inputs {:.3} ms/tick over {} gaps",
                self.network.as_secs_f64() * 1000. / (ticks - 3.),
                len - 1
            );
        }
        for (name, (_, cost)) in &self.systems {
            if cost / ticks >= 0.01 {
                println!("    {name} {:.3}", cost / ticks);
            }
        }
        Ok(())
    }
}

fn direct(n: usize) -> Result<Timing> {
    let dir = tempfile::tempdir()?;
    let mut game = Game::open(&dir.path().join("direct"), 5, Scene::GROUNDS)?;
    let mut meter = Timing::default();
    for (name, count) in PHASES {
        for k in 0..count {
            let inputs = (0..n).map(|i| command(name, i, k)).collect::<Vec<_>>();
            let start = clock();
            for (i, input) in inputs.into_iter().enumerate() {
                game.apply(i, input)?;
            }
            if name == "drive" {
                meter.controls += start.elapsed();
                meter.steps(&mut game);
                meter.batch(start.elapsed(), &game)?;
            } else {
                for _ in 0..3 {
                    game.step();
                }
            }
        }
    }
    game.saves.finish()?;
    meter.report("direct")?;
    Ok(meter)
}

pub fn profile() -> Result<()> {
    for n in [1, SEATS] {
        let plain = direct(n)?;
        let mut net = Timing::default();
        traffic(n, Drive::Spread, Some(&mut net))?;
        net.report("loopback")?;
        ensure!(plain.poses == net.poses, "network changed vehicle motion");
        println!("All {} sets of {n} poses match.", net.poses.len());
    }
    Ok(())
}

#[cfg(test)]
#[test]
#[ignore = "three complete eight-driver mud drives"]
fn the_host_keeps_the_same_poses_and_ground_at_every_worker_count() -> Result<()> {
    // The solver pool is shared for the life of the process. Give every
    // size a fresh host, with the same commands and stores as --profile-traffic.
    const CHILD: &str = "OXEL_MUD_DRIVE";
    const STAMP: &str = "host-state ";
    if std::env::var_os(CHILD).is_some() {
        let dir = tempfile::tempdir()?;
        let mut game = Game::open(&dir.path().join("mud"), 5, Scene::GROUNDS)?;
        let mut poses = Vec::new();
        for (name, count) in PHASES {
            for k in 0..count {
                for i in 0..SEATS {
                    game.apply(i, command(name, i, k))?;
                }
                for _ in 0..3 {
                    game.step();
                    if name == "drive" {
                        let frame = game.guests.view(&game.domain);
                        ensure!(frame.len() == SEATS);
                        poses.extend(frame.into_iter().map(|row| row.pose));
                    }
                }
            }
        }
        ensure!(poses.len() == 180 * SEATS && game.dug == [20; SEATS]);
        let vehicles = oxel_chunks::digest(&state::encode(*b"POSE", 1, &poses)?);
        let ground = oxel_chunks::digest(&game.domain.checkpoint_with_body_rows()?);
        game.saves.finish()?;
        println!("{STAMP}{vehicles:02x?} {ground:02x?}");
        return Ok(());
    }
    let drive = |threads: usize| -> Result<String> {
        let output = std::process::Command::new(std::env::current_exe()?)
            .args([
                "--ignored",
                "--nocapture",
                "the_host_keeps_the_same_poses_and_ground_at_every_worker_count",
            ])
            .env(CHILD, "1")
            .env("OXEL_GROUND_WORKERS", threads.to_string())
            .env("RAYON_NUM_THREADS", threads.to_string())
            .output()?;
        ensure!(
            output.status.success(),
            "{threads} workers: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report = String::from_utf8(output.stdout)?;
        let stamp = report
            .lines()
            .find_map(|l| l.split_once(STAMP).map(|(_, stamp)| stamp))
            .context("child did not finish the drive")?;
        println!("{threads} workers {stamp}");
        Ok(stamp.to_owned())
    };
    let serial = drive(1)?;
    for n in [6, 8] {
        assert_eq!(
            drive(n)?,
            serial,
            "{n} workers changed a pose or the ground"
        );
    }
    Ok(())
}
