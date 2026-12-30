//! Compare the actual QUIC clients to the sampled host without charging
//! these scans to the time of the production tick or the network worker.
use super::*;
use crate::{Key, Window};
use oxel_ground::{Imprints, Texel};
use std::{collections::BTreeMap, sync::mpsc};

pub(super) type Sample = Result<(usize, Window, Location, Arc<Imprints>)>;
pub(super) const FINISH: [(&str, usize); 2] = [("brake", HZ_NET), ("hold", 12 * HZ_NET)];
const N: usize = 256 * 256;

#[derive(Default)]
struct History {
    stamps: [Option<u64>; 2],
    // Zero while correct, otherwise index into the host times.
    since: Vec<[u16; 2]>,
    wrong: usize,
}

#[derive(Default)]
struct Seat {
    tiles: BTreeMap<Key, History>,
    longest: [f64; 2],
    last_wrong: f64,
    wrong: usize,
    moving: usize,
    samples: usize,
    missed: usize,
}

fn age(longest: &mut [f64; 2], times: &[f64], since: &mut [u16; 2], different: [bool; 2]) {
    let at = times.len() - 1;
    for k in 0..2 {
        if different[k] {
            if since[k] == 0 {
                since[k] = at as u16;
            }
        } else if since[k] != 0 {
            longest[k] = longest[k].max(times[at] - times[usize::from(since[k])]);
            since[k] = 0;
        }
    }
}

impl Seat {
    fn observe(&mut self, times: &[f64], area: Window, host: &Imprints, shown: &Imprints) {
        let at = times.len() - 1;
        let now = times[at];
        let mut source = vec![Texel::default(); N];
        let mut target = source.clone();
        let mut va = [[0; 4]; 256];
        let mut vb = va;
        assert!(
            shown
                .changed_since(0)
                .all(|k| shown.stamp(k).is_none() || area.contains(k))
        );
        self.tiles.retain(|&key, t| {
            if area.contains(key) {
                return true;
            }
            if t.wrong > 0 {
                for pair in &mut t.since {
                    age(&mut self.longest, times, pair, [false; 2]);
                }
            }
            false
        });
        self.wrong = 0;
        let [[x0, z0], [x1, z1]] = area.corners();
        for z in z0..=z1 {
            for x in x0..=x1 {
                let key = [x, z];
                let stamps = [host.stamp(key), shown.stamp(key)];
                if stamps == [None; 2] && !self.tiles.contains_key(&key) {
                    continue;
                }
                let t = self.tiles.entry(key).or_default();
                if stamps != t.stamps {
                    t.stamps = stamps;
                    host.read(key, &mut source);
                    shown.read(key, &mut target);
                    host.veil(key, &mut va);
                    shown.veil(key, &mut vb);
                    t.wrong = 0;
                    t.since.resize(N, [0; 2]);
                    for (i, ((a, b), since)) in
                        source.iter().zip(&target).zip(&mut t.since).enumerate()
                    {
                        let marked = *a != Texel::default();
                        let visible = *b != Texel::default();
                        let cell = (i / 4096) * 16 + (i % 256) / 16;
                        let cover = (marked || visible) && va[cell] != vb[cell];
                        let wrong = a != b || cover;
                        let visible_error = cover
                            || a.mark() != b.mark()
                            || (a.height() - b.height()).abs() > 0.001001;
                        age(&mut self.longest, times, since, [wrong, visible_error]);
                        t.wrong += usize::from(wrong);
                        if marked {
                            self.samples += 1;
                            self.missed += usize::from(!visible);
                        }
                    }
                    if stamps == [None; 2] {
                        self.tiles.remove(&key);
                        continue;
                    }
                }
                self.wrong += t.wrong;
            }
        }
        if self.wrong > 0 {
            self.last_wrong = now;
        }
    }
}

pub(super) struct Check {
    from: mpsc::Receiver<Sample>,
    seats: Vec<Seat>,
    times: Vec<f64>,
    held: f64,
    contacts: usize,
    farthest: f64,
}

pub(super) fn channel(n: usize) -> (mpsc::Sender<Sample>, Check) {
    let (tx, from) = mpsc::channel();
    (
        tx,
        Check {
            from,
            seats: (0..n).map(|_| Seat::default()).collect(),
            times: vec![0.],
            held: 0.,
            contacts: 0,
            farthest: 0.,
        },
    )
}
impl Check {
    pub fn compare(&mut self, name: &str, domain: &Domain) -> Result<()> {
        let now = domain.diagnostics().time;
        self.times.push(now);
        if name == "hold" && self.held == 0. {
            self.held = now;
        }
        let mut seen = 0u16;
        for _ in 0..self.seats.len() {
            let (i, area, at, picture) = self.from.recv_timeout(Duration::from_secs(45))??;
            // Check all four outer corners against the driver's position.
            // Then every measured texel belongs to the near view.
            let [[x0, z0], [x1, z1]] = area.corners();
            for x in [x0, x1 + 1] {
                for z in [z0, z1 + 1] {
                    let [dx, _, dz] = Location::at_cell(16 * x, 16 * z).relative_to(at);
                    self.farthest = self.farthest.max(libm::hypot(dx, dz));
                }
            }
            ensure!(self.farthest <= 20., "view extends beyond 20 m");
            ensure!(seen & (1 << i) == 0, "duplicate seat");
            seen |= 1 << i;
            let s = &mut self.seats[i];
            if name == "drive" {
                s.moving += picture.len();
            }
            s.observe(&self.times, area, domain.imprints(), &picture);
        }
        if name == "drive" && domain.imprints().contact_ends().next().is_some() {
            self.contacts += 1;
        }
        Ok(())
    }

    pub fn report(self) -> Result<()> {
        println!("farthest corner from any driver {:.3} m", self.farthest);
        println!("contact samples during drive {}/60", self.contacts);
        for (i, s) in self.seats.iter().enumerate() {
            println!(
                "print seat {i} longest unequal {:.3} s, visible {:.3} s, exact {:.3} s after hold, {} wrong at end, {:.2}% of changed marked texels reached",
                s.longest[0],
                s.longest[1],
                (s.last_wrong - self.held + 1. / HZ_NET as f64).max(0.),
                s.wrong,
                100. * (1. - s.missed as f64 / s.samples.max(1) as f64)
            );
        }
        for s in &self.seats {
            ensure!(s.moving > 0 && s.samples > 0, "driver never saw a print");
            ensure!(s.wrong == 0, "prints failed to converge");
        }
        ensure!(self.contacts > 0, "the contacts were absent");
        Ok(())
    }
}

#[test]
#[ignore = "real eight-seat QUIC rigs and one fast buggy"]
fn moving_views_converge_at_every_texel() -> Result<()> {
    for (n, test) in [
        (1, Drive::Fast),
        (8, Drive::Grid),
        (8, Drive::WetGrid),
        (8, Drive::Spread),
        (8, Drive::WetSpread),
    ] {
        traffic(n, test, None)?;
    }
    Ok(())
}
