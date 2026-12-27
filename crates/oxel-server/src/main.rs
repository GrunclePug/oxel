//! A repeatable headless drive on real loopback sockets. The rig advances
//! the sockets every 5 ms of simulated time, independently of physics.
mod client;
mod host;
mod strip;

use anyhow::{Context, Result, ensure};
use client::{Driver, Viewer};
use host::{Host, Wire, position};
use oxel_net::loopback::Conditions;
use oxel_net::{Drive, Request};
use std::fs::File;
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
    fn new(host: Host, rtt: u32) -> Result<Self> {
        let conditions = Conditions {
            one_way_ms: rtt / 2,
            lose_every: NonZeroU32::new(19),
        };
        Ok(Self {
            host,
            viewers: Default::default(),
            wires: [Wire::new(conditions)?, Wire::new(conditions)?],
        })
    }

    fn receive_updates(&mut self, now: u32) -> Result<()> {
        for (v, wire) in self.viewers.iter_mut().zip(&mut self.wires) {
            v.receive(wire, now)?;
        }
        Ok(())
    }

    /// Stop the clock, finish outstanding records, then disconnect both peers.
    fn leave(mut self, start: u32, save: Option<&Path>) -> Result<Strip> {
        for now in (start..=start + 2000).step_by(5) {
            self.host.receive(&mut self.wires, now)?;
            self.receive_updates(now)?;
            if now.is_multiple_of(50) {
                if self.host.caught_up() {
                    for wire in &mut self.wires {
                        wire.up.send(now, Request::Leave.encode(&mut [0; 13]))?;
                    }
                } else {
                    self.host.publish(&mut self.wires, now, false)?;
                }
            }
            if self.host.empty() {
                for v in &self.viewers {
                    ensure!(
                        v.strip.records().map(|c| &c.bytes).eq(self
                            .host
                            .strip
                            .records()
                            .map(|c| &c.bytes)),
                        "peer missed a record"
                    );
                }
                if let Some(path) = save {
                    self.host.strip.save(path)?;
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
    let mut session = Session::new(Host::new(), rtt)?;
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
            session.host.step(&mut session.wires, prev, dt)?;
            if now.is_multiple_of(50) {
                session.host.publish(&mut session.wires, now, true)?;
                if first_rut.is_none() && session.host.strip.ruts().iter().all(|&d| d >= 10) {
                    first_rut = Some(now);
                }
            }
        }
        session.receive_updates(now)?;
        if tick {
            if now < END {
                let input = Request::Drive(script(now));
                session.wires[0].up.send(now, input.encode(&mut [0; 13]))?;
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
        "RTT {rtt} ms | forward {z:.2} m | first pair of ruts seen after {lag} ms | applied input age p95 {} ms | error p95 driver {local:.2} cm, observer {distant:.2} cm | driver correction p95 {correction:.2} cm",
        p95(&mut driver.echoes)
    );
    for (name, wire) in ["driver", "observer"].into_iter().zip(&session.wires) {
        let (up, down) = (wire.up.traffic(), wire.down.traffic());
        println!(
            "  {name} over {END} ms: {} B up, {} B down, {}/{} datagrams dropped",
            up.bytes,
            down.bytes,
            up.lost + down.lost,
            up.packets + down.packets
        );
    }
    ensure!(
        local < 10. && correction < 10.,
        "driver drift or correction over budget"
    );
    session.leave(END, Some(path))
}

fn rejoin(path: &Path, rtt: u32) -> Result<()> {
    let strip = Strip::read(File::open(path)?)?;
    let host = Host::restored(strip)?;
    let observer = Session::new(host, rtt)?.leave(0, None)?;
    // The parent compares the returning observer's bytes with its first visit.
    observer.write(std::io::stdout().lock())
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    if let Some(mode) = args.next() {
        ensure!(mode == "--rejoin", "run with no arguments for the proof");
        let path = args.next().context("missing region")?;
        let rtt = args
            .next()
            .context("missing delay")?
            .to_string_lossy()
            .parse()?;
        ensure!(matches!(rtt, 30 | 80 | 150), "unknown delay");
        return rejoin(Path::new(&path), rtt);
    }
    for rtt in [30, 80, 150] {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("mud");
        let original = drive(&path, rtt)?;
        let mut expected = Vec::new();
        original.write(&mut expected)?;
        let child = Command::new(std::env::current_exe()?)
            .arg("--rejoin")
            .arg(&path)
            .arg(rtt.to_string())
            .output()?;
        ensure!(
            child.status.success(),
            "rejoin failed: {}",
            String::from_utf8_lossy(&child.stderr)
        );
        ensure!(child.stdout == expected, "changed records after restart");
        println!(
            "  restarted: {} cubes, {} B framed, deepest ruts left/right {:?} mm, byte-identical",
            original.records().count(),
            expected.len(),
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
        let mut session = Session::new(Host::new(), 80)?;
        let input = Request::Drive(script(0));
        session.wires[0].up.send(0, input.encode(&mut [0; 13]))?;
        for now in (0..50).step_by(5) {
            session.receive_updates(now)?;
        }
        session.host.step(&mut session.wires, 35, 0.015)?;
        session.host.publish(&mut session.wires, 50, true)?;
        session.receive_updates(90)?;
        assert_eq!(session.viewers[0].state.unwrap().applied, 0);
        session.host.step(&mut session.wires, 50, 0.015)?;
        session.host.publish(&mut session.wires, 65, true)?;
        session.receive_updates(105)?;
        assert_eq!(session.viewers[0].state.unwrap().applied, 1);
        Ok(())
    }
}
