//! The production controls, simulation, area query, writer and QUIC streams.
//! A complete batch starts each measured turn, independent of machine speed.
mod timing;
use super::*;
use crate::Client;
use std::{net::Ipv4Addr, thread};
use timing::Timing;
pub use timing::profile;

const HZ_NET: usize = 20;
pub(super) const PHASES: [(&str, usize); 4] =
    [("warm", 10), ("idle", 20), ("dig", 20), ("drive", 60)];

pub fn measure() -> Result<()> {
    for n in [2, 4, 8] {
        traffic(n, None)?;
    }
    Ok(())
}

pub(super) fn command(name: &str, i: usize, k: usize) -> Input {
    let drive = name == "drive";
    // A server-only run has no wardrobe. Budget a changing, poorly
    // compressible picture of every moving guest at the maximum rate.
    let finish = drive.then(|| {
        let mut f = crate::Finish::default();
        let mut seed = (1 + i + SEATS * (k / (HZ_NET / 2))) as u32;
        for cell in f.0.as_flattened_mut() {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            *cell = (seed >> 24) as u8 % 192;
        }
        f
    });
    Input {
        finish: finish.map(|f| (crate::Kind::Pickup, f)),
        seat: Some(i as u8),
        drive: oxel_vehicle::Controls {
            throttle: if drive { 0.65 } else { 0. },
            brake: !drive,
            ..Default::default()
        },
        dig: (name == "dig").then_some([
            strips::middle(4),
            26. + 8. * (i / 2) as f64 + 0.05 * k as f64,
        ]),
        ..Default::default()
    }
}

fn driver(at: SocketAddrV4, i: usize) -> Result<()> {
    let mut client = Client::connect(at)?;
    let mut turns = 0;
    let mut start = None;
    let mut last = None;
    for (name, count) in PHASES {
        let (rx, tx) = (client.received, client.sent);
        let mut edits = 0;
        for k in 0..count {
            let drive = name == "drive";
            let input = command(name, i, k);
            let frame = client.exchange(input)?;
            turns += 1;
            ensure!(
                usize::from(frame.seat) == i && frame.tick == 3 * turns,
                "missed tick"
            );
            let pos = frame.mine().context("missing driver")?.pose.at;
            if drive {
                start.get_or_insert(pos);
                last = Some(pos);
            }
            if name == "dig" {
                ensure!(frame.dug[i] == k as u32 + 1, "dig missed");
            }
            edits += frame.cells.len();
        }
        println!(
            "{name} seat {i} down {} up {} B/s, {edits} changes",
            (client.received - rx) * HZ_NET / count,
            (client.sent - tx) * HZ_NET / count
        );
    }
    let dz = last
        .context("empty drive")?
        .relative_to(start.context("no start")?)[2];
    println!("seat {i} drove {dz:.2} m");
    ensure!(dz > 0.5, "stationary driver");
    Ok(())
}

#[expect(
    clippy::disallowed_methods,
    reason = "Measure host time after input arrives and before the response queue."
)]
fn traffic(n: usize, mut profile: Option<&mut Timing>) -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut game = Game::open(&dir.path().join("traffic"), 5, Scene::GROUNDS)?;
    let mut listener = Listener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))?;
    let at = listener.address;
    let mut file = tempfile::NamedTempFile::new_in(std::env::temp_dir())?;
    std::io::Write::write_all(&mut file, &listener.certificate)?;
    file.into_temp_path().persist(certificate(at))?;
    println!("{n} clients, three ticks per batch, application bytes");
    let players: Vec<_> = (0..n)
        .map(|i| thread::spawn(move || driver(at, i)))
        .collect();
    let mut seen = vec![None; n];
    let mut finishes: Vec<_> = (0..n).map(|_| Finishes::default()).collect();
    for (name, count) in PHASES {
        let mut costs = vec![];
        for batch in 0..count {
            let wait = Instant::now();
            let mut requests = Vec::with_capacity(n);
            for _ in 0..n {
                let Some(Event::Request(call)) = listener.events.blocking_recv() else {
                    anyhow::bail!("driver disconnected");
                };
                let input = Input::parse(&call.input)?;
                requests.push((usize::from(input.seat.context("no seat")?), input, call));
            }
            requests.sort_by_key(|r| r.0);
            let begin = Instant::now();
            let mut meter = profile.as_deref_mut().filter(|_| name == "drive");
            for (i, (seat, input, _)) in requests.iter().enumerate() {
                ensure!(
                    i == *seat && input.ack == seen[i].map(|s: Receipt| s.area.root),
                    "out of order"
                );
                game.apply(i, *input)?;
            }
            if let Some(m) = &mut meter {
                // Exclude admission and the gap after the last dig.
                if batch != 0 {
                    m.network += begin - wait;
                }
                m.controls += begin.elapsed();
                m.steps(&mut game);
                let scan = Instant::now();
                game.land.scan(&mut game.domain)?;
                m.bands += scan.elapsed();
                let save = Instant::now();
                game.checkpoint(false, None)?;
                m.save += save.elapsed();
            } else {
                game.advance(3, None)?;
            }
            let compare = Instant::now();
            for (i, _, call) in requests {
                let mut frame = game.view(i, seen[i])?;
                finishes[i].delta(&mut frame);
                seen[i] = Some(game.land.receipt(game.focus(i as u8)));
                if let Some(m) = &meter {
                    m.reply(call, frame);
                } else {
                    call.pages(frame.pages());
                }
            }
            game.land.collect(seen.iter().flatten().map(|r| r.cut))?;
            let elapsed = begin.elapsed();
            costs.push(elapsed.as_secs_f64() * 1000.);
            if let Some(m) = meter {
                m.compare += compare.elapsed();
                m.batch(elapsed, &game)?;
            }
        }
        costs.sort_by(f64::total_cmp);
        println!(
            "{n} {name} batch/3 ms median {:.2} p95 {:.2} worst {:.2}, late {}/{}",
            costs[count / 2] / 3.,
            costs[(95 * count).div_ceil(100) - 1] / 3.,
            costs[count - 1] / 3.,
            costs.iter().filter(|&&ms| ms > 50.).count(),
            count
        );
    }
    for p in players {
        p.join().expect("driver")?;
    }
    std::fs::remove_file(certificate(at))?;
    game.save(true)?;
    let (_, bytes) = game.saves.finish()?;
    if profile.is_some() && bytes.commits > 0 {
        let mean = |d: Duration| d.as_secs_f64() * 1000. / bytes.commits as f64;
        println!(
            "writer over whole run, {} commits, mean ms/commit prepare {:.3} publish {:.3}",
            bytes.commits,
            mean(bytes.prepare),
            mean(bytes.publish)
        );
    }
    println!("durable {bytes:?}");
    Ok(())
}
