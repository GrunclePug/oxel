//! Heat that the snow can absorb without sharing a face.
//!
//! While no liquid escapes, every melting column receives the same heat.
//! Its depth, pressed depth and mass of ice all shrink in proportion. The
//! only other events are the instants when colder columns reach zero. Keep
//! those times in order. A sample then advances all the stocks in the tile
//! without a read of the original columns or a trip through the flow solver.
use super::{AHEAD_S, Air, Clock, Interval, Key, Patch, sampling};
use crate::atlas::SIDE;
use crate::checkpoint::invalid;
use oxel_hydro::MELT_J_M3;
use std::io;

const CELLS: usize = SIDE * SIDE;

struct Visit {
    row: usize,
    from: f64,
    to: f64,
    warm: usize,
    heat: f64,
    melt: f64,
}

impl Visit {
    fn exchange(&mut self, starts: &[f64], power: f64) {
        let row = &starts[self.row * CELLS..][..CELLS];
        self.heat += power * (self.to - self.from);
        self.melt += thaw(row, &mut self.warm, self.from, self.to) * power / MELT_J_M3;
    }
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Packs {
    pub draws: sampling::Draws,
    // Integrated heat per unit area of a column at zero [J/m²].
    heat: Vec<f64>,
    // Sum of melt across the fine cells [m of water equivalent].
    melt: Vec<f64>,
    // Number of thawed columns and the remaining thaw times [s].
    warm: Vec<usize>,
    starts: Vec<f64>,
    // Both unmodified stocks are needed to recover the writer's exact
    // cell-order sums without regenerating the whole site at the barrier.
    baseline: Vec<[f64; 2]>,
    #[serde(skip)]
    pending: Vec<Option<usize>>,
    #[serde(skip)]
    work: Vec<Visit>,
    #[serde(skip)]
    pub stats: crate::GroundSampling,
}

impl Packs {
    fn add(
        &mut self,
        key: Key,
        [since, now]: [f64; 2],
        air: Air,
        urgency: f64,
        starts: &[f64; CELLS],
        baseline: [f64; 2],
    ) {
        let row = self.heat.len();
        self.draws.add(key, now, urgency);
        self.starts.extend_from_slice(starts);
        self.baseline.push(baseline);
        let mut first = Visit {
            row,
            from: since,
            to: now,
            warm: 0,
            heat: 0.,
            melt: 0.,
        };
        first.exchange(&self.starts, air.heat());
        self.heat.push(first.heat);
        self.melt.push(first.melt);
        self.warm.push(first.warm);
        self.pending.push(None);
        self.work.reserve(row + 1);
    }

    pub fn step(&mut self, from: f64, to: f64, centre: Key, air: Air) {
        self.stats = crate::GroundSampling {
            held: self.heat.len(),
            full: self.heat.len() == sampling::CAPACITY,
            ..Default::default()
        };
        if self.heat.is_empty() {
            return;
        }
        // Adjacent rounds may select the same member. Merge its intervals
        // before handing out disjoint rows, then publish in draw order.
        let Self {
            draws,
            heat,
            melt,
            warm,
            starts,
            pending,
            work,
            stats,
            ..
        } = self;
        draws.run(from, to, centre, |i, then, now| {
            if let Some(j) = pending[i] {
                work[j].to = now;
            } else {
                pending[i] = Some(work.len());
                work.push(Visit {
                    row: i,
                    from: then,
                    to: now,
                    heat: heat[i],
                    melt: melt[i],
                    warm: warm[i],
                });
            }
        });
        let power = air.heat();
        crate::workers::each(work, 64, |_, row| row.exchange(starts, power));
        stats.sampled = work.len();
        for row in work.drain(..) {
            stats.elapsed_s = stats.elapsed_s.max(row.to - row.from);
            pending[row.row] = None;
            heat[row.row] = row.heat;
            melt[row.row] = row.melt;
            warm[row.row] = row.warm;
        }
    }
    pub fn remove(&mut self, key: Key) {
        if let Some(i) = self.draws.remove(key) {
            self.heat.swap_remove(i);
            self.melt.swap_remove(i);
            self.warm.swap_remove(i);
            self.baseline.swap_remove(i);
            self.pending.swap_remove(i);
            let last = self.heat.len() * CELLS;
            self.starts.copy_within(last.., i * CELLS);
            self.starts.truncate(last);
        }
    }
    pub fn heat(&self, key: Key, now: f64, air: Air) -> Option<f64> {
        let i = self.draws.find(key)?;
        Some(self.heat[i] + air.heat() * (now - self.draws.last(i)))
    }
    fn melted(&self, now: f64, air: Air) -> f64 {
        self.melt
            .iter()
            .enumerate()
            .map(|(i, &m)| {
                let mut warm = self.warm[i];
                let extra = thaw(
                    &self.starts[i * CELLS..][..CELLS],
                    &mut warm,
                    self.draws.last(i),
                    now,
                );
                m + extra * air.heat() / MELT_J_M3
            })
            .sum::<f64>()
            * crate::CELL
            * crate::CELL
    }
}

// The integral of the number of melting columns [column seconds].
fn thaw(starts: &[f64], warm: &mut usize, from: f64, to: f64) -> f64 {
    let mut duration = *warm as f64 * (to - from);
    while let Some(&t) = starts.get(*warm).filter(|&&t| t <= to) {
        duration += to - t;
        *warm += 1;
    }
    duration
}

impl Clock {
    pub(in crate::atlas) fn hold(&mut self, t: &Patch) -> bool {
        if !self.air.heating()
            || !t.active
            || !t.altered
            || t.wet
            || t.draining
            || t.film.any()
            || t.contacted
            || t.jostled
            || t.forcing_site
            || t.hosts
            || t.covered.any()
            || t.seeping
            || t.fading
            || t.received_drain
            || t.pace.hurries
            || t.data
                .iter()
                .any(|c| c.env.water.depth != 0. || c.env.soak != 0. || c.env.front != 0.)
            || self.packs.draws.keys().len() >= sampling::CAPACITY
        {
            return false;
        }
        let since = self.now - t.pace.waits;
        let rate = self.air.heat() / MELT_J_M3;
        let mut release = f64::INFINITY;
        let mut starts = [f64::INFINITY; CELLS];
        let mut count = 0;
        let mut fraction = 0.0_f64;
        for i in 0..SIDE * SIDE {
            let c = t.fine(i);
            let e = &c.env;
            if e.water.depth != 0.
                || e.soak != 0.
                || e.front != 0.
                || e.pore_water > e.pore_capacity()
                || c.layer.moisture != c.surface_moisture(&Default::default())
                || e.water.vx != 0.
                || e.water.vz != 0.
                || e.water.cargo != [0.; 16]
                || e.displacement != 0.
                || e.previous_displacement != 0.
                || e.stress_pa != 0.
                || e.snow_velocity != [0.; 2]
                || e.snow_liquid > 0. && (e.snow_temp_c != 0. || e.snow_swe <= 0.)
            {
                return false;
            }
            if e.snow_swe == 0. {
                continue;
            }
            let onset = since + self.air.until_thaw(&c);
            let room = e.melt_room();
            release = release.min(onset + room / rate).min(e.snow_age_limit());
            if release <= self.now + 2. * self.ahead.max(AHEAD_S) {
                return false;
            }
            fraction = fraction.max(e.snow_liquid / e.snow_swe);
            starts[count] = onset;
            count += 1;
        }
        if count == 0 {
            return false;
        }
        starts[..count].sort_unstable_by(f64::total_cmp);
        let urgency = 1.
            + (10. * fraction).min(1.)
            + (8. / (release - self.now)).min(1.)
            + (self.air.heat() / 200.).min(1.);
        let baseline = [t.baseline.snow_swe_m3, t.baseline.snow_liquid_m3];
        self.packs.add(
            t.key,
            [since, self.now],
            self.air,
            urgency,
            &starts,
            baseline,
        );
        self.register(t.key, since, release);
        true
    }

    pub(in crate::atlas) fn held(&self, key: Key) -> bool {
        self.packs.draws.find(key).is_some()
    }
    pub(in crate::atlas) fn melt_m3(&self) -> f64 {
        self.packs.melted(self.now, self.air)
    }
    #[cfg(feature = "store")]
    pub(in crate::atlas) fn initial_snow(&self, key: Key) -> [f64; 2] {
        let i = self
            .packs
            .draws
            .find(key)
            .expect("pinned snow has a heat row");
        self.packs.baseline[i]
    }
    pub(in crate::atlas) fn reindex(&mut self) -> io::Result<()> {
        let p = &mut self.packs;
        p.draws.reindex(self.now)?;
        let n = p.draws.keys().len();
        if p.heat.len() != n
            || p.baseline.len() != n
            || p.melt.len() != n
            || p.starts.len() != n * CELLS
            || p.warm.len() != n
        {
            return Err(invalid("quiet snow rows"));
        }
        p.pending.resize(n, None);
        p.work.reserve(n);
        for (i, key) in p.draws.keys().iter().enumerate() {
            let starts = &p.starts[i * CELLS..][..CELLS];
            let Some(&(since, due)) = self.start.get(key) else {
                return Err(invalid("missing quiet snow clock"));
            };
            let last = p.draws.last(i);
            if !(since..=due).contains(&last)
                || !self.wake.contains(&(due.to_bits(), *key))
                || !starts.is_sorted()
                || starts.iter().any(|t| !(since..=f64::INFINITY).contains(t))
                || starts.partition_point(|&t| t <= last) != p.warm[i]
                || !(0.0..f64::INFINITY).contains(&p.heat[i])
                || !(0.0..f64::INFINITY).contains(&p.melt[i])
            {
                return Err(invalid("quiet snow interval"));
            }
        }
        Ok(())
    }
}

impl Interval {
    pub(super) fn warm(self, c: &mut super::GroundCell, heat: f64) {
        let start = self.air.until_thaw(c);
        if start >= self.seconds {
            c.env.snow_temp_c = self.temperature(c.env.snow_swe, c.env.snow_temp_c);
            return;
        }
        c.env.snow_temp_c = 0.;
        let melt = (heat - self.air.heat() * start).max(0.) / MELT_J_M3;
        c.env.retain_melt(melt);
        c.sync();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_hydro::Forcing;

    #[test]
    fn heat_rows_cost_one_budget_and_book_both_sides_of_the_exchange() {
        let air = Air::new(Forcing {
            heat_transfer_wm2k: 10.,
            air_temp_c: 5.,
            ..Default::default()
        });
        let starts = std::array::from_fn(|i| (i / 8) as f64);
        let seconds = 55.;
        let actual = |n: usize, hz: usize| {
            let mut packs = Packs::default();
            for k in 0..n {
                packs.add([k as i128, -70], [0., 0.], air, 1., &starts, [0.; 2]);
            }
            let mut total = 0;
            let mut oldest = 0.0_f64;
            let h = hz as f64;
            let clock = std::time::Instant::now();
            for i in 0..seconds as usize * hz {
                packs.step(i as f64 / h, (i + 1) as f64 / h, [0; 2], air);
                oldest = oldest.max(packs.stats.elapsed_s);
                total += packs.stats.sampled;
            }
            let time = clock.elapsed().as_secs_f64() / (seconds * h);
            eprintln!(
                "{n} packs, {hz} Hz, {total} rows, longest {oldest:.6} s, {:.3} µs/step",
                time * 1e6
            );
            let energy: f64 = starts.iter().map(|&t| (seconds - t) * air.heat()).sum();
            let area = n as f64 * crate::CELL * crate::CELL;
            let absorbed = packs.melted(seconds, air) * MELT_J_M3;
            assert!((absorbed / (area * energy) - 1.).abs() < 1e-11);
            assert!(oldest <= 4. + 1. / h);
            assert!(total <= 1024 * seconds as usize);
            packs
        };
        for n in [200, 2_000] {
            let a = actual(n, 60);
            // The long step takes the range-parallel path. Every tile saw
            // the same heat, independently of how its draws were grouped.
            let b = actual(n, 4);
            assert_eq!(a.heat, b.heat);
            for (&x, &y) in a.melt.iter().zip(&b.melt) {
                assert!((x - y).abs() < 1e-14);
            }
        }
    }
}
