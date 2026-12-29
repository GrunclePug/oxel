//! Only the menu host, its advertised address and the interactive player API.
mod relay;

use anyhow::{Context, Result, ensure};
use oxel_ground::{IMPRINT_TEXELS, Location, Texel};
use oxel_server::{Frame, Input, Kind, Player, Scene, Surface, grounds::strips, local, tile};
use relay::Relay;
use std::{
    net::SocketAddrV4,
    path::Path,
    thread,
    time::{Duration, Instant},
};

fn controls(seat: u8, drive: bool) -> Input {
    Input {
        seat: Some(seat),
        drive: oxel_vehicle::Controls {
            throttle: if drive { 0.65 } else { 0. },
            brake: !drive,
            ..Default::default()
        },
        ..Default::default()
    }
}

// Between the lanes, clear of the measured tiles and near the stopping point.
const PIT_Z: f64 = 29.;
fn pit(frame: &Frame) -> Option<Option<Surface>> {
    let key = Location::new(strips::middle(4), 0., PIT_Z).cell;
    frame.cells.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

struct Window {
    player: Player,
    frame: Frame,
    link: Relay,
    pit: Option<Surface>,
}

impl Window {
    fn open(host: SocketAddrV4, seat: u8) -> Result<Self> {
        let (link, player, frame) = Relay::join(host, controls(seat, false))?;
        ensure!(frame.seat == seat && frame.mine().is_some());
        Ok(Self {
            player,
            pit: pit(&frame).flatten(),
            frame,
            link,
        })
    }

    fn sample(&mut self, drive: bool) {
        self.input(controls(self.frame.seat, drive));
    }

    fn input(&mut self, input: Input) {
        if let Some((frame, reset)) = self.player.sample(input) {
            if reset {
                self.pit = None;
            }
            if let Some(value) = pit(&frame) {
                self.pit = value;
            }
            self.frame = frame;
        }
    }

    fn trucks(&self) -> Result<[(usize, Location); 2]> {
        let truck = |i| {
            let mut rows = self
                .frame
                .guests
                .iter()
                .filter(|g| g.kind == Kind::Pickup && g.owner == Some(i));
            let g = rows.next().context("missing pickup")?;
            ensure!(
                rows.next().is_none() && g.driver == Some(i),
                "duplicate or unoccupied pickup"
            );
            Ok::<_, anyhow::Error>((g.id, g.pose.at))
        };
        Ok([truck(0)?, truck(1)?])
    }

    // One tile behind each pickup, cleared by both rear wheels. Ignore
    // fresh contacts under the parked tyres while the views catch up.
    fn trail(&self, start: Location) -> Vec<Texel> {
        let mut out = vec![Texel::default(); (16 * IMPRINT_TEXELS).pow(2)];
        if let Some(prints) = &self.frame.prints {
            prints.read(tile(start.cell), &mut out);
        }
        out
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "Pace interactive sampling against elapsed time"
)]
fn until(hz: u32, mut ready: impl FnMut() -> bool) -> Result<()> {
    let start = Instant::now();
    let period = Duration::from_secs_f64(1. / f64::from(hz));
    let mut next = start;
    while !ready() {
        ensure!(
            start.elapsed() < Duration::from_secs(45),
            "timed out at {hz} Hz"
        );
        next += period;
        if next < Instant::now() {
            next = Instant::now() + period;
        }
        thread::sleep(next.saturating_duration_since(Instant::now()));
    }
    Ok(())
}

fn host(dir: &Path, hz: u32) -> Result<(thread::JoinHandle<Result<()>>, SocketAddrV4)> {
    let path = dir.join("address");
    let file = dir.join("world");
    let port = path.clone();
    let host = thread::spawn(move || local(&file, &port, Scene::GROUNDS));
    until(hz, || path.exists() || host.is_finished())?;
    if host.is_finished() {
        host.join().expect("starting host")?;
        anyhow::bail!("host exited before admission");
    }
    let at = std::fs::read_to_string(path)?.parse::<SocketAddrV4>()?;
    ensure!(*at.ip() == std::net::Ipv4Addr::LOCALHOST);
    Ok((host, at))
}

fn marked(tile: &[Texel]) -> usize {
    tile.iter().filter(|t| t.mark() > 0.).count()
}

#[expect(
    clippy::disallowed_methods,
    reason = "Report actual wall time for two host lifetimes"
)]
fn visit(hz: u32) -> Result<()> {
    let began = Instant::now();
    let dir = tempfile::tempdir()?;
    let (first, at) = host(dir.path(), hz)?;
    let mut a = Window::open(at, 0)?;
    let mut b = Window::open(at, 1)?;
    let starts = b.trucks()?.map(|(_, p)| p);
    let driving = Instant::now();
    let mut samples = 0;
    until(hz, || {
        samples += 1;
        for w in [&mut a, &mut b] {
            let i = usize::from(w.frame.seat);
            let dz = w
                .frame
                .mine()
                .expect("assigned pickup")
                .pose
                .at
                .relative_to(starts[i])[2];
            w.sample(dz < 3.);
        }
        [&a, &b].iter().all(|w| {
            w.trucks().is_ok_and(|cars| {
                cars.iter()
                    .zip(starts)
                    .all(|((_, p), s)| p.relative_to(s)[2] >= 3.)
            })
        })
    })
    .context("driving")?;
    eprintln!(
        "{} samples per window in {:.3} s",
        samples,
        driving.elapsed().as_secs_f64()
    );
    let brake = a.frame.tick;
    until(hz, || {
        a.sample(false);
        b.sample(false);
        a.frame.tick >= brake + 120
            && b.frame.tick >= brake + 120
            && starts.iter().all(|&p| {
                let row = a.trail(p);
                marked(&row) > 100 && row == b.trail(p)
            })
    })
    .context("settling both trails")?;
    let parked = a.trucks()?;
    let tracks = starts.map(|p| a.trail(p));
    eprintln!(
        "{hz} Hz travel {:?} m, marks {:?}",
        [0, 1].map(|i| parked[i].1.relative_to(starts[i])[2]),
        tracks.each_ref().map(|t| marked(t))
    );
    ensure!(
        a.link.impaired() && b.link.impaired(),
        "expected loss and reordering on both links"
    );
    drop(b);
    until(hz, || {
        a.sample(false);
        a.frame
            .guests
            .iter()
            .any(|g| g.id == parked[1].0 && g.driver.is_none())
    })
    .context("parking seat 1")?;
    let base =
        (Scene::GROUNDS.create)().generated_cell(Location::new(strips::middle(4), 0., PIT_Z).cell);
    let height = |cell: Option<Surface>| cell.map_or(base, |s| s.apply(base)).surface().height;
    let before = height(a.pit);
    // Wait for each acknowledgement. The input mailbox can coalesce clicks
    // and one shallow cut can settle back into the surrounding wet mud.
    const CUTS: u32 = 3;
    for count in 1..=CUTS {
        a.input(Input {
            dig: Some([strips::middle(4), PIT_Z]),
            ..controls(0, false)
        });
        until(hz, || {
            a.sample(false);
            a.frame.dug[0] >= count
        })
        .context("digging while seat 1 is away")?;
        eprintln!(
            "cut {count}, depth {:.1} mm",
            (before - height(a.pit)) * 1000.
        );
    }
    let mut b = Window::open(at, 1)?;
    let check = |a: &mut Window, b: &mut Window| -> Result<()> {
        until(hz, || {
            a.sample(false);
            b.sample(false);
            a.pit.is_some()
                && a.pit == b.pit
                && [&a, &b].iter().all(|w| {
                    w.frame.dug[0] == CUTS
                        && w.trucks().is_ok()
                        && (0..2).all(|i| w.trail(starts[i]) == tracks[i])
                })
        })
        .with_context(|| {
            format!(
                "ticks {:?}, pits {:?}, marks {:?}, differing texels {:?}",
                [a.frame.tick, b.frame.tick],
                [a.pit, b.pit],
                [&a, &b].map(|w| starts.map(|p| marked(&w.trail(p)))),
                [&a, &b].map(|w| [0, 1].map(|i| w
                    .trail(starts[i])
                    .iter()
                    .zip(&tracks[i])
                    .filter(|(x, y)| x != y)
                    .count()))
            )
        })?;
        let depth = before - height(a.pit);
        eprintln!("shared depth {:.1} mm", depth * 1000.);
        ensure!(depth > 0.01, "lost excavation, depth {depth} m");
        let mut largest = 0_f64;
        for w in [a, b] {
            for ((id, p), (was, at)) in w.trucks()?.into_iter().zip(parked) {
                let squared = p.relative_to(at).iter().map(|d| d * d).sum::<f64>();
                largest = largest.max(squared);
                ensure!(
                    id == was && squared < 0.05_f64.powi(2),
                    "pickup moved {id} {:?}",
                    p.relative_to(at)
                );
            }
        }
        eprintln!(
            "largest pickup displacement {:.2} mm",
            largest.sqrt() * 1000.
        );
        Ok(())
    };
    check(&mut a, &mut b).context("live return")?;
    let tick = a.frame.tick;
    drop((a, b));
    first.join().expect("first host")?;
    let (second, at) = host(dir.path(), hz)?;
    let mut b = Window::open(at, 1)?;
    ensure!(b.frame.tick >= tick);
    let mut a = Window::open(at, 0)?;
    check(&mut a, &mut b).context("fresh host")?;
    drop((a, b));
    second.join().expect("reopened host")?;
    eprintln!(
        "{hz} Hz elapsed {:?}, {} B world",
        began.elapsed(),
        dir.path().join("world").metadata()?.len()
    );
    Ok(())
}

#[test]
fn both_drivers_find_their_tracks_on_return_and_restart() -> Result<()> {
    for hz in [30, 60, 144] {
        visit(hz)?;
    }
    Ok(())
}
