//! The lip of a plunging breaker: a part of the crest that leaves the water,
//! flies and comes back. A column of water cannot hang over, so the tiles say
//! where and how high a front breaks and ballistic sheets carry the crest
//! through the air. Here along one row of cells.
use crate::sea::surf::{G, Surf};

/// Water of the lip over the square of the height (Feddersen 2023, 2024) and
/// its speed over that of the wave (Erinin 2023). Both are put in.
pub const WATER: f64 = 0.18;
pub const SPEED: f64 = 1.32;
/// Battjes 1974, slope over the root of steepness at the breaking point: gentler
/// ones spill, steeper ones surge up the beach without a lip.
const PLUNGE: std::ops::Range<f64> = 0.4..2.;

/// One sheet of the lip.
#[derive(Clone, Copy, Debug)]
pub struct Sheet {
    pub at: [f64; 2],
    pub speed: [f64; 2],
    /// Per metre of crest, m2.
    pub water: f64,
    lip: usize,
    tip: bool,
}
/// What one lip did.
#[derive(Clone, Copy, Debug)]
pub struct Told {
    pub time: f64,
    pub height: f64,
    pub water: f64,
    /// Speed of the wave.
    pub wave: f64,
    /// Slope number, plunging above 0.4.
    pub number: f64,
    /// Hollow it closed, m2, once down.
    pub hollow: f64,
    pub tip: f64,
}
pub struct Lips {
    /// Period of the waves that arrive, s. The far sea knows it.
    pub period: f64,
    pub flying: Vec<Sheet>,
    pub told: Vec<Told>,
    /// Water and push along x taken from the tiles, and given back.
    pub taken: [f64; 2],
    pub given: [f64; 2],
    last: Vec<f64>,
    was: Vec<bool>,
}
impl Lips {
    pub fn new(t: &Surf, period: f64) -> Self {
        let n = t.n[0];
        Self {
            period,
            flying: vec![],
            told: vec![],
            taken: [0.; 2],
            given: [0.; 2],
            last: vec![-1e9; n],
            was: vec![false; n],
        }
    }
    pub fn step(&mut self, t: &mut Surf, dt: f64) {
        let n = t.n[0];
        for i in 3..n - 3 {
            // A front that was not there a moment ago.
            let new = (t.white[i] >= 1.) && !self.was[i - 3..=i + 3].iter().any(|w| *w);
            if new && t.time - self.last[i] > 0.5 * self.period {
                self.throw(t, i);
            }
        }
        self.was = t.white.iter().map(|w| *w >= 1.).collect();
        self.fly(t, dt);
    }
    /// From the crest behind the front at `i`.
    fn throw(&mut self, t: &mut Surf, i: usize) {
        let (n, dx) = (t.n[0], t.dx);
        let mut crest = i;
        while crest > 1 && t.level(crest - 1) > t.level(crest) {
            crest -= 1
        }
        let mut trough = i;
        while trough + 2 < n && t.level(trough + 1) < t.level(trough) {
            trough += 1
        }
        let height = t.level(crest) - t.level(trough);
        let still = t.depth[trough];
        let slope = (t.bed[(trough + 2).min(n - 1)] - t.bed[crest.saturating_sub(2)])
            / ((trough + 4 - crest) as f64 * dx);
        let long = G * self.period * self.period / std::f64::consts::TAU;
        let number = slope.max(0.) / (height / long).sqrt();
        let wave = (G * (still + height)).sqrt();
        self.last[crest..=trough].fill(t.time);
        // The top half of the crest gives it, the highest cells the most, and
        // none more than half of what it has.
        let half = t.level(crest) - 0.5 * height;
        let mut from = crest;
        while from > 1 && t.level(from - 1) > half {
            from -= 1
        }
        let share: Vec<f64> = (from..=i).map(|k| (t.level(k) - half).max(0.)).collect();
        let sum: f64 = share.iter().sum();
        let part = |k: usize, share: f64| {
            (WATER * height * height * share / sum).min(0.5 * t.depth[k] * dx)
        };
        let parts: Vec<f64> = (from..=i)
            .zip(share)
            .map(|(k, share)| part(k, share))
            .collect();
        let throws = PLUNGE.contains(&number) && sum > 0.;
        let water = if throws { parts.iter().sum() } else { 0. };
        let lip = self.told.len();
        self.told.push(Told {
            time: t.time,
            height,
            water,
            wave,
            number,
            hollow: 0.,
            tip: 0.,
        });
        if water == 0. {
            return;
        }
        let top = t.level(crest);
        for (k, part) in (from..=i).zip(parts) {
            // It flies faster than the crest; the crest pays for that.
            let push = part * SPEED * wave;
            t.add(k, -part / dx, [-push / dx, 0.]);
            self.taken = [self.taken[0] + part, self.taken[1] + push];
        }
        // The tiles spread an upright front over some cells. It stands where
        // they come near the trough.
        let foot = (i..trough)
            .find(|&k| t.level(k) < top - 0.75 * height)
            .unwrap_or(trough);
        let edge = t.at(foot)[0] - 0.5 * dx;
        for s in 0..8 {
            let back = s as f64 / 8.;
            self.flying.push(Sheet {
                at: [edge - back * 0.3 * height, top - 0.1 * height * back],
                speed: [SPEED * wave, 0.],
                water: water / 8.,
                lip,
                tip: s == 0,
            });
        }
    }
    fn fly(&mut self, t: &mut Surf, dt: f64) {
        let (dx, n) = (t.dx, t.n[0]);
        let (told, given) = (&mut self.told, &mut self.given);
        self.flying.retain_mut(|s| {
            let old = s.at;
            s.speed[1] -= G * dt;
            s.at = [
                old[0] + s.speed[0] * dt,
                old[1] + (s.speed[1] + 0.5 * G * dt) * dt,
            ];
            let i = ((s.at[0] / dx) as usize).min(n - 1);
            let l = &mut told[s.lip];
            // Air between the tip and the water, seen from the wave.
            if s.tip {
                l.hollow +=
                    (0.5 * (old[1] + s.at[1]) - t.level(i)).max(0.) * (s.speed[0] - l.wave) * dt;
            }
            if s.at[1] > t.level(i) && s.speed[1] <= 0. || s.speed[1] == 0. {
                return true;
            }
            if s.tip {
                l.tip = s.speed[0] / l.wave
            }
            t.add(i, s.water / dx, [s.water * s.speed[0] / dx, 0.]);
            *given = [given[0] + s.water, given[1] + s.water * s.speed[0]];
            false
        });
    }
}
