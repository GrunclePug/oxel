//! The production controls, simulation, area query, writer and QUIC streams.
//! A complete batch starts each measured turn, independent of machine speed.
use super::*;
use crate::Client;
use std::{net::Ipv4Addr, thread};

const HZ_NET: usize = 20;
const PHASES: [(&str, usize); 4] = [("warm", 10), ("idle", 20), ("dig", 20), ("drive", 60)];

pub fn measure() -> Result<()> {
    for n in [2, 4, 8] {
        traffic(n)?;
    }
    Ok(())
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
            let input = Input {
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
            };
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
fn traffic(n: usize) -> Result<()> {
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
        for _ in 0..count {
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
            for (i, (seat, input, _)) in requests.iter().enumerate() {
                ensure!(
                    i == *seat && input.ack == seen[i].map(|s: Receipt| s.area.root),
                    "out of order"
                );
                game.apply(i, *input)?;
            }
            game.advance(3)?;
            for (i, _, call) in requests {
                let mut frame = game.view(i, seen[i])?;
                finishes[i].delta(&mut frame);
                seen[i] = Some(game.land.receipt(game.focus(i as u8)));
                call.pages(frame.pages());
            }
            game.land.collect(seen.iter().flatten().map(|r| r.cut))?;
            costs.push(begin.elapsed().as_secs_f64() * 1000.);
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
    println!("durable {bytes:?}");
    Ok(())
}
