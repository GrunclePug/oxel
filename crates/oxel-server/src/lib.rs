//! The same session runs in a standalone server and a headless lab host.
pub mod net;
pub mod grounds;
pub mod presentation;
mod visible;
pub use visible::*;
mod player;
pub use player::Player;
#[cfg(test)]
mod portable;
mod protocol;
pub use protocol::*;
pub use restart::world::{Scene, local, serve};
mod client;
pub mod crew;
pub use crew::{Aboard, Crew};
mod contacts;
mod dig;
mod eight;
mod host;
mod join;
mod measure;
mod profile;
mod restart;
mod rig;
mod rollback;
mod save;
mod strip;
mod sync;

use anyhow::{Context, Result, ensure};
use client::{Coverage, Driver, Viewer};
use host::{Host, Wire, position};
use crate::net::loopback::Conditions;
use crate::net::{Drive, Request};
use std::num::NonZeroU32;
use std::path::Path;
use std::process::Command;
use strip::Strip;

const END: u32 = 6000;

fn script(now: u32) -> Drive {
    Drive {
        seq: now + 1,
        throttle: match now {
            500..2400 => 135,
            2400..4300 => 78,
            _ => 0,
        },
        brake: !(500..4700).contains(&now),
        steer: 0,
    }
}

struct Session {
    host: Host,
    viewers: [Viewer; 2],
    wires: [Wire; 2],
}

impl Session {
    fn new(root: &Path, rtt: u32) -> Result<Self> {
        let conditions = Conditions {
            one_way_ms: rtt / 2,
            lose_every: NonZeroU32::new(19),
        };
        Ok(Self {
            host: Host::new(&root.join("host"))?,
            viewers: [
                Viewer::new(&root.join("driver"))?,
                Viewer::new(&root.join("observer"))?,
            ],
            wires: [Wire::admit(conditions, 0)?, Wire::admit(conditions, 1)?],
        })
    }

    fn receive_updates(&mut self, now: u32) -> Result<()> {
        for (v, wire) in self.viewers.iter_mut().zip(&mut self.wires) {
            if let Coverage::MissingParent = v.receive(wire, now)? {
                // A gap during live play needs the latest volatile state.
                // The durable tree may still represent an older frame.
                let transfer = join::fetch(&self.host.live, &v.live, 4)?;
                wire.recovery[0] += transfer.up;
                wire.recovery[1] += transfer.down;
                v.frame = v.live.head()?;
                v.strip = Strip::load(&v.live, v.frame)?;
            }
            wire.flush(now)?;
        }
        Ok(())
    }

    /// The harness stops physics before draining the two ordered streams.
    fn leave(mut self) -> Result<Strip> {
        let target = self.host.frame;
        for now in (END..=END + 2000).step_by(5) {
            self.host.receive(&mut self.wires, now);
            self.receive_updates(now)?;
            if now.is_multiple_of(50) {
                for (viewer, wire) in self.viewers.iter().zip(&mut self.wires) {
                    if viewer.frame == target {
                        ensure!(viewer.strip == self.host.strip, "different client heights");
                        wire.up.send(now, Request::Leave.encode(&mut [0; 8]))?;
                    }
                }
            }
            if self.host.empty() {
                let saved = self.host.saves.drain()?;
                ensure!(
                    saved.root == target.root
                        && Strip::load(&self.host.disk, saved)? == self.host.strip,
                    "drain missed changes"
                );
                for viewer in &self.viewers {
                    join::fetch(&self.host.disk, &viewer.disk, 4)?;
                    ensure!(
                        Strip::load(&viewer.disk, saved)? == viewer.strip,
                        "client cache differs"
                    );
                }
                let [_, observer] = self.viewers;
                return Ok(observer.strip);
            }
        }
        anyhow::bail!("delivery or leave timed out")
    }
}

fn error_cm(truth: [f64; 3], estimate: [f64; 3]) -> f64 {
    truth
        .into_iter()
        .zip(estimate)
        .map(|(a, b)| (a - b) * (a - b))
        .sum::<f64>()
        .sqrt()
        * 100.
}

fn p95<T: Copy + PartialOrd>(values: &mut [T]) -> T {
    values.sort_unstable_by(|a, b| a.partial_cmp(b).expect("finite observations"));
    values[(values.len() * 95).div_ceil(100) - 1]
}

fn drive(path: &Path, rtt: u32) -> Result<Strip> {
    let mut session = Session::new(path, rtt)?;
    let mut driver = Driver::new();
    let mut errors = [Vec::with_capacity(360), Vec::with_capacity(360)];
    let mut corrections = Vec::with_capacity(120);
    let mut previous = None;
    let mut prev = 0;
    let mut first_rut = None;
    for now in (0..=END).step_by(5) {
        // Integrate with controls available at the START of the interval.
        let tick = matches!(now % 50, 0 | 15 | 35);
        if tick && now > 0 {
            let dt = f64::from(now - prev) / 1000.;
            driver.step(now, dt, script(prev));
            session.host.step(&mut session.wires, prev, dt);
            if now.is_multiple_of(50) {
                session.host.publish(&mut session.wires, now)?;
                if first_rut.is_none() && session.host.strip.ruts().iter().all(|&d| d >= 10) {
                    first_rut = Some(now);
                }
            }
        }
        session.receive_updates(now)?;
        if tick {
            if now < END {
                let input = Request::Drive(script(now));
                session.wires[0].up.send(now, input.encode(&mut [0; 8]))?;
            }
            prev = now;
            let truth = position(&session.host.world.pose());
            if let Some(s) = session.viewers[0].state {
                let predicted = driver.estimate(now, s)?;
                if let Some(old) = previous.replace(s)
                    && old.time_us != s.time_us
                {
                    corrections.push(error_cm(driver.estimate(now, old)?, predicted));
                }
                errors[0].push(error_cm(truth, predicted));
            }
            if let Some(seen) = session.viewers[1].estimate(now) {
                errors[1].push(error_cm(truth, seen));
            }
        }
    }
    let z = position(&session.host.world.pose())[2];
    ensure!((5.0..22.0).contains(&z), "drive outside track: {z} m");
    let [driver, observer] = &mut session.viewers;
    let lag =
        observer.first_rut.context("no live ruts")? - first_rut.context("no wheel contact")?;
    ensure!(
        driver.echoes.len() >= 90 && observer.arrivals >= 90,
        "too few snapshots"
    );
    let [own, remote] = &mut errors;
    ensure!(
        own.len() >= 300 && remote.len() >= 300,
        "too few position samples"
    );
    let correction = p95(&mut corrections);
    let local = p95(own);
    let distant = p95(remote);
    println!(
        "RTT {rtt} ms | forward {z:.2} m | first pair of ruts seen after {lag} ms | input age at receipt p95 {} ms | error p95 driver {local:.2} cm, observer {distant:.2} cm | driver correction p95 {correction:.2} cm",
        p95(&mut driver.echoes)
    );
    for (name, wire) in ["driver", "observer"].into_iter().zip(&session.wires) {
        let (up, down) = (wire.up.traffic(), wire.down.traffic());
        let places = wire.places.traffic();
        println!(
            "  {name} over {END} ms: {} B up, {} B down, {}/{} frames dropped, {} reordered",
            up.bytes + wire.recovery[0],
            down.bytes + places.bytes + wire.recovery[1],
            up.lost + down.lost + places.lost,
            up.packets + down.packets + places.packets,
            up.reordered + down.reordered
        );
        println!(
            "  deferred {} publications, recovery bytes {:?}",
            wire.deferred, wire.recovery
        );
    }
    ensure!(
        local < 10. && correction < 10.,
        "driver drift or correction over budget"
    );
    session.leave()
}

fn rejoin(path: &Path) -> Result<()> {
    ensure!(path.join("host").is_file(), "missing saved world");
    let server = Host::new(&path.join("host"))?;
    let head = server.disk.head()?;
    ensure!(head.version > 0, "empty world");
    ensure!(
        Strip::sample(&server.world)? == server.strip,
        "changed physical heights on reload"
    );
    ensure!(
        !join::logged(&server.disk, head)?.is_empty(),
        "missing saved slices"
    );
    for name in ["driver", "observer"] {
        let viewer = Viewer::new(&path.join(name))?;
        let transfer = join::fetch(&server.disk, &viewer.disk, 1)?;
        ensure!(
            transfer.rounds == 0 && transfer.bands == 0,
            "unnecessary terrain download"
        );
        let received = viewer.strip;
        ensure!(received == server.strip, "changed heights on rejoin");
        if name == "observer" {
            use std::io::Write;
            std::io::stdout().lock().write_all(&received.bytes())?;
        }
    }
    Ok(())
}

pub fn run() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    if let Some(mode) = args.next() {
        if mode == "--restart" {
            let shared = match args.next() {
                None => false,
                Some(flag) if flag == "--shared-keys" => true,
                _ => anyhow::bail!("expected --restart [--shared-keys]"),
            };
            return restart::proof(shared);
        }
        if mode == "--resume" {
            return restart::resume(Path::new(&args.next().context("missing save")?));
        }
        if mode == "--bumps" {
            return restart::world::bumps();
        }
        if mode == "--profile-traffic" {
            return restart::world::traffic::profile();
        }
        if mode == "--traffic" {
            return restart::world::traffic::measure();
        }
        if mode == "--grounds" {
            return restart::world::proof();
        }
        if mode == "--serve" {
            let arg = |s: std::ffi::OsString| {
                s.into_string()
                    .map_err(|_| anyhow::anyhow!("invalid argument"))
            };
            let address = arg(args.next().context("expected 127.0.0.1:<port>")?)?.parse()?;
            let path = args.next().context("expected world path")?;
            let period = args
                .next()
                .map(|s| -> Result<u32> { Ok(arg(s)?.parse()?) })
                .transpose()?
                .unwrap_or(5);
            ensure!(
                args.next().is_none(),
                "expected --serve 127.0.0.1:<port> FILE [SECONDS]"
            );
            return restart::world::serve(address, Path::new(&path), period, Scene::GROUNDS);
        }
        if mode == "--cadence" {
            return restart::cadence::measure();
        }
        if mode == "--sizes" {
            return restart::sizes();
        }
        if mode == "--eight" {
            return eight::proof();
        }
        if mode == "--profile-eight" {
            return eight::profile();
        }
        if mode == "--late" {
            return eight::late();
        }
        if mode == "--rollback" {
            let path = args.next().context("missing output CSV")?;
            return rollback::proof(Path::new(&path));
        }
        if mode == "--contacts" {
            let path = args.next().context("missing output CSV")?;
            return contacts::proof(Path::new(&path));
        }
        if mode == "--saves" {
            return measure::saves();
        }
        if mode == "--measure" {
            measure::bursts()?;
            return measure::hour();
        }
        if mode == "--hour" {
            return measure::hour();
        }
        if mode == "--bursts" {
            return measure::bursts();
        }
        ensure!(mode == "--rejoin", "run with no arguments for the proof");
        let path = args.next().context("missing region")?;
        return rejoin(Path::new(&path));
    }
    dig::proof()?;
    for rtt in [30, 80, 150] {
        let dir = tempfile::tempdir()?;
        let path = dir.path();
        let original = drive(path, rtt)?;
        let expected = original.bytes();
        let child = Command::new(std::env::current_exe()?)
            .arg("--rejoin")
            .arg(path)
            .output()?;
        ensure!(
            child.status.success(),
            "rejoin failed: {}",
            String::from_utf8_lossy(&child.stderr)
        );
        ensure!(child.stdout == expected, "changed records after restart");
        println!(
            "  restarted: {} heights, deepest ruts left/right {:?} mm, byte-identical",
            expected.len() / 2,
            original.ruts()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_control_arriving_at_40_ms_cannot_change_the_step_from_35_to_50() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut session = Session::new(dir.path(), 80)?;
        let input = Request::Drive(script(0));
        session.wires[0].up.send(0, input.encode(&mut [0; 8]))?;
        for now in (0..50).step_by(5) {
            session.receive_updates(now)?;
        }
        session.host.step(&mut session.wires, 35, 0.015);
        session.host.publish(&mut session.wires, 50)?;
        session.receive_updates(90)?;
        assert_eq!(session.viewers[0].state.unwrap().applied, 0);
        session.host.step(&mut session.wires, 50, 0.015);
        session.host.publish(&mut session.wires, 65)?;
        session.receive_updates(105)?;
        assert_eq!(session.viewers[0].state.unwrap().applied, 1);
        Ok(())
    }
}
