//! Off-graph heat for an immobile snowpack. Under the same weather it
//! nears the temperature of the air as an exponential of the time, so one step over
//! any time is as good as all the ticks in it, however long each was. Schedule the
//! first possible discharge before removing the hydraulic stencil. Ice may
//! melt in place but neither water nor ice may cross a face here.
use super::{GroundCell, Key, Patch, Places};
use oxel_hydro::{Forcing, dry_snow_temperature};
use std::collections::BTreeSet;
mod retained;
mod sampling;

/// Snow that may begin to melt within this many seconds stays awake. That is longer
/// than any tick of a game, and none knows how long the next one will be.
const AHEAD_S: f64 = 0.5;

/// The part of the weather that warms dry snow.
#[derive(Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct Air {
    solar: f64,
    carries: f64,
    celsius: f64,
}

impl Air {
    pub(super) fn new(f: Forcing) -> Self {
        Self {
            solar: f.solar_wm2,
            carries: f.heat_transfer_wm2k.max(0.),
            celsius: f.air_temp_c,
        }
    }
    fn forcing(self) -> Forcing {
        Forcing {
            solar_wm2: self.solar,
            heat_transfer_wm2k: self.carries,
            air_temp_c: self.celsius,
            ..Forcing::default()
        }
    }
    /// What a pack at the melting point receives, W/m².
    fn heat(self) -> f64 {
        self.solar + self.carries * self.celsius
    }
    /// Can a pack at the melting point receive latent heat?
    pub(super) fn heating(self) -> bool {
        self.heat() > 0.
    }
    /// Seconds until the pack is at the melting point.
    fn until_thaw(self, c: &GroundCell) -> f64 {
        let e = &c.env;
        if !self.heating() || e.snow_swe <= 0. {
            return f64::INFINITY;
        }
        let deficit = -e.snow_temp_c.min(0.);
        let capacity = capacity(e.snow_swe);
        if self.carries > 0. {
            (deficit * self.carries / self.heat()).ln_1p() * capacity / self.carries
        } else {
            deficit * capacity / self.heat()
        }
    }
    /// Whether some of it may melt within the next `dt` seconds or before anybody asks
    /// again.
    pub(crate) fn next_thaws(self, c: &GroundCell, dt: f64) -> bool {
        self.enters_phase(c.env.snow_swe, c.env.snow_temp_c, AHEAD_S.max(2. * dt))
    }
    /// Whether [`oxel_hydro::Column`] would let some of it melt in one step of
    /// `time` seconds. It has the same terms in the same order there.
    fn enters_phase(self, swe: f64, t: f64, time: f64) -> bool {
        self.heating() && swe > 0. && swe * t.min(0.) * 1000. * 2100. + time * self.heat() >= 0.
    }
}

fn capacity(swe: f64) -> f64 {
    swe * 1000. * 2100.
}

#[derive(Clone, Copy, Default)]
pub(super) struct Interval {
    air: Air,
    seconds: f64,
    held_j_m2: Option<f64>,
}
impl Interval {
    /// The temperature of dry snow below zero after all that time.
    fn temperature(self, swe: f64, t: f64) -> f64 {
        dry_snow_temperature(swe, t, self.air.forcing(), self.seconds)
    }
    pub(super) fn apply(self, t: &mut Patch) {
        t.thermal |= self.held_j_m2.is_some();
        if self.seconds <= 0. {
            return;
        }
        debug_assert_eq!(t.level, 0);
        t.bed_changed();
        for c in &mut t.data {
            self.advance(c);
        }
    }
    pub(super) fn advance(self, c: &mut GroundCell) {
        if self.seconds <= 0. || c.env.snow_swe <= 0. || c.env.water.depth > 0. {
            return;
        }
        if let Some(heat) = self.held_j_m2 {
            self.warm(c, heat);
        } else if c.env.snow_liquid == 0. {
            c.env.snow_temp_c = self.temperature(c.env.snow_swe, c.env.snow_temp_c);
        }
    }
}

/// One entry per *stored* snow patch independent of observer residence.
/// A change of the weather ends this interval, a change of the tick does not.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Clock {
    air: Air,
    /// Seconds of all ticks so far.
    now: f64,
    /// Since when, and when it may thaw.
    start: Places<(f64, f64)>,
    /// The latter by its bits, which sort positive numbers as their values do.
    wake: BTreeSet<(u64, Key)>,
    // The versioned checkpoint appendix follows the older fixed clock.
    #[serde(skip)]
    packs: retained::Packs,
    #[serde(skip)]
    ahead: f64,
}
impl Clock {
    #[cfg(feature = "store")]
    pub(super) fn intersects(&self, lo: Key, hi: Key) -> bool {
        self.start.intersects(lo, hi)
    }
    pub(super) fn changed(&self, air: Air) -> bool {
        self.air != air
    }
    pub(super) fn begin(&mut self, air: Air) {
        debug_assert!(self.start.is_empty());
        self.air = air;
    }
    pub(super) fn record(&mut self, air: Air, dt: f64, centre: Key) -> bool {
        debug_assert!(self.start.is_empty() || !self.changed(air));
        self.air = air;
        self.packs.step(self.now, self.now + dt, centre, air);
        self.now += dt;
        self.due().is_some()
    }
    pub(super) fn due(&self) -> Option<Key> {
        self.wake.first().and_then(|&(time, k)| {
            (f64::from_bits(time) <= self.now + self.ahead.max(AHEAD_S)).then_some(k)
        })
    }
    pub(super) fn retire(&mut self, t: &Patch) {
        debug_assert_eq!(t.level, 0);
        let wait = t
            .data
            .iter()
            .map(|c| self.air.until_thaw(c))
            .fold(f64::INFINITY, f64::min);
        // The time that it still waits to make up for has begun before.
        let since = self.now - t.pace.waits;
        let due = (since + wait).max(self.now);
        self.register(t.key, since, due);
    }
    fn register(&mut self, key: Key, since: f64, due: f64) {
        if due.is_finite() {
            self.wake.insert((due.to_bits(), key));
        }
        let old = self.start.insert(key, (since, due));
        debug_assert!(old.is_none());
    }
    pub(super) fn interval(&self, k: Key) -> Interval {
        let seconds = self.start.get(&k).map_or(0., |p| self.now - p.0);
        Interval {
            air: self.air,
            seconds,
            held_j_m2: self.packs.heat(k, self.now, self.air),
        }
    }
    pub(super) fn sleeping(&self, k: Key) -> bool {
        self.start.get(&k).is_some() || self.held(k)
    }
    pub(super) fn resume(&mut self, k: Key) -> Interval {
        let Some((then, due)) = self.start.remove(&k) else {
            return Interval::default();
        };
        if due.is_finite() {
            self.wake.remove(&(due.to_bits(), k));
        }
        let held_j_m2 = self.packs.heat(k, self.now, self.air);
        if held_j_m2.is_some() {
            self.packs.remove(k);
        }
        Interval {
            air: self.air,
            seconds: self.now - then,
            held_j_m2,
        }
    }
}

impl super::Atlas {
    /// A time jump must reserve receiving faces before any discharge.
    pub(crate) fn prepare_climate(&mut self, f: Forcing, dt: f64) {
        self.climate.ahead = 2. * dt;
        self.replan |= self.climate.due().is_some();
        self.begin_climate(f);
    }

    pub(crate) fn samples_heat(&self) -> bool {
        let draws = &self.climate.packs.draws;
        draws.seed != 0 || !draws.keys().is_empty()
    }

    pub(crate) fn write_heat(&self, out: Vec<u8>) -> std::io::Result<Vec<u8>> {
        if self.samples_heat() {
            postcard::to_extend(&self.climate.packs, out).map_err(crate::checkpoint::invalid)
        } else {
            Ok(out)
        }
    }

    pub(crate) fn read_heat(&mut self, input: &mut &[u8]) -> std::io::Result<()> {
        self.climate.packs = crate::checkpoint::take(input)?;
        self.climate.reindex()
    }
}

impl crate::Domain {
    /// The last step's quiet work, including exhaustion of the draw budget.
    pub fn sampling(&self) -> crate::GroundSampling {
        self.bed.map.climate.packs.stats
    }

    pub(crate) fn sampling_seed(&self) -> u64 {
        self.bed.map.climate.packs.draws.seed
    }

    /// Key the service order of quiet land by the world's seed. The order
    /// uses simulated time, independently of worker count and display rate.
    pub fn set_sampling_seed(&mut self, seed: u64) {
        self.bed.map.climate.packs.draws.seed = seed;
    }
}

// A dry cell's temperature is the only column property that can change
// while its cold content exceeds the current heat pulse. Stage a block
// before committing any of it: a single wet or thawing child takes the
// complete group through Column::advance_column and re-restriction.
use crate::ground::Residual;
const BLOCK: usize = 1 + 4 + 16 + 64;

struct Temperatures {
    values: [f64; BLOCK],
    changed: bool,
    next_thaws: bool,
    soon: bool,
    /// The time that it makes up for at once, and the longest until its next turn.
    over: Interval,
    turn: f64,
    ahead: f64,
}

/// Heat that the pack lacks to melt, J/m², below zero.
fn swe_heat(e: &oxel_hydro::Column) -> f64 {
    e.snow_swe * e.snow_temp_c.min(0.) * 1000. * 2100.
}

fn children(i: usize, n: usize) -> [usize; 4] {
    let first = i / n * 4 * n + 2 * (i % n);
    [first, first + 1, first + 2 * n, first + 2 * n + 1]
}

impl Temperatures {
    fn stage(
        &mut self,
        c: &GroundCell,
        i: usize,
        n: usize,
        levels: &[Residual],
        slot: usize,
    ) -> Option<f64> {
        let e = &c.env;
        let t = if e.snow_swe == 0. {
            e.snow_temp_c
        } else if let Some((r, lower)) = levels.split_last() {
            // An intervening coarse edit needs the full conservative
            // residual projection, including subcell water distribution.
            if r.mean[i] != *c {
                return None;
            }
            let mut heat = 0.;
            for (j, k) in children(i, n).into_iter().enumerate() {
                let leaf = &r.pixels[k];
                let value = self.stage(leaf, k, 2 * n, lower, slot * 4 + j + 1)?;
                heat += 0.25 * leaf.env.snow_swe * value;
            }
            heat / e.snow_swe
        } else {
            // The branch of Column::snow in which no ice or water changes.
            let Interval { air, seconds, .. } = self.over;
            if e.snow_swe == 0. || swe_heat(e) + seconds * air.heat() >= 0. {
                return None;
            }
            let t = self.over.temperature(e.snow_swe, e.snow_temp_c);
            self.next_thaws |= air.enters_phase(e.snow_swe, t, self.ahead);
            self.soon |= air.enters_phase(e.snow_swe, t, self.turn);
            self.changed |= t != e.snow_temp_c;
            t
        };
        self.values[slot] = t;
        Some(t)
    }
    fn commit(&self, c: &mut GroundCell, i: usize, n: usize, levels: &mut [Residual], slot: usize) {
        if c.env.snow_swe == 0. {
            return;
        }
        c.env.snow_temp_c = self.values[slot];
        if let Some((r, lower)) = levels.split_last_mut() {
            r.mean[i].env.snow_temp_c = c.env.snow_temp_c;
            for (j, k) in children(i, n).into_iter().enumerate() {
                self.commit(&mut r.pixels[k], k, 2 * n, lower, slot * 4 + j + 1);
            }
        }
    }
}

/// Seconds between two turns of dry snow that only warms or cools. Nothing in
/// it changes in that time that anybody could see or feel.
const TURN: f64 = 1.;

/// What `dry_conduction` did.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Conduction {
    pub changed: bool,
    /// The next step may melt some of it, or one before its next turn.
    pub thaws: [bool; 2],
}

impl Patch {
    /// Whether dry snow of this tile has its turn in a step that ends at `now`.
    pub(crate) fn conducts_at(&self, now: f64, dt: f64) -> bool {
        self.turns(TURN, now, dt)
    }
    /// The same for something that a tile does once in so many seconds. The turns of
    /// neighbours lie apart, so that no tick does them all.
    pub(crate) fn turns(&self, every: f64, now: f64, dt: f64) -> bool {
        let part = self.key[0]
            .wrapping_mul(29)
            .wrapping_add(self.key[1].wrapping_mul(13))
            .rem_euclid(64);
        let turn = |t: f64| (t / every + part as f64 / 64.).floor();
        turn(now) != turn(now - dt)
    }
    /// Warm or cool a dry cell for `seconds`, in ticks of `dt` now. None if it is not
    /// dry or some of it may melt meanwhile.
    pub(crate) fn dry_conduction(
        &mut self,
        i: usize,
        epoch: u64,
        f: Forcing,
        dt: f64,
        seconds: f64,
    ) -> Option<Conduction> {
        let n = self.n();
        let c = &self.data[i];
        let e = &c.env;
        if e.snow_swe <= 0.
            || e.water.depth != 0.
            || e.snow_liquid != 0.
            || e.pore_water != 0.
            || e.stress_pa != 0.
            || e.displacement != 0.
            || e.previous_displacement != 0.
            || e.water.cargo != [0.; 16]
            || e.water.vx != 0.
            || e.water.vz != 0.
            || self.level > 3
        {
            return None;
        }
        let mut heat = Temperatures {
            values: [0.; BLOCK],
            changed: false,
            next_thaws: false,
            soon: false,
            over: Interval {
                air: Air::new(f),
                seconds,
                held_j_m2: None,
            },
            turn: TURN + AHEAD_S.max(2. * dt),
            ahead: AHEAD_S.max(2. * dt),
        };
        heat.stage(c, i, n, &self.finer, 0)?;
        if heat.changed {
            heat.commit(&mut self.data[i], i, n, &mut self.finer, 0);
            self.alter(epoch);
            self.edits += 1;
        }
        Some(Conduction {
            changed: heat.changed,
            thaws: [heat.next_thaws, heat.soon],
        })
    }
}

#[cfg(test)]
mod clock_tests {
    use super::*;
    use crate::divide::Scenario;
    use crate::site::Site;
    #[test]
    fn dry_thermal_equilibrium_is_an_exact_fixed_point() {
        let f = Forcing {
            heat_transfer_wm2k: 10.,
            air_temp_c: -2.,
            ..Default::default()
        };
        for level in 0..=3 {
            let mut patch = Patch::new([0, 0], &Site::divide(Scenario::Rollover, 42), 0);
            for (i, c) in patch.data.iter_mut().enumerate() {
                *c = GroundCell::default();
                c.env.snow_swe = (i + 1) as f64 * 1.13e-4;
                c.env.snow_depth = c.env.snow_swe / 0.15;
                c.env.snow_temp_c = -2.;
                c.sync();
            }
            patch.adapt(level);
            let old = patch.data.clone();
            for i in 0..patch.data.len() {
                assert_eq!(
                    patch.dry_conduction(i, 1, f, 1. / 60., 1. / 60.),
                    Some(Conduction::default()),
                    "level={level} cell={i}"
                );
            }
            assert_eq!(old, patch.data);
        }
    }

    #[test]
    fn phase_decision_matches_the_column_on_either_side_of_zero_enthalpy() {
        let f = Forcing {
            heat_transfer_wm2k: 10.,
            air_temp_c: 25.,
            ..Default::default()
        };
        let dt = 1. / 60.;
        let air = Air::new(f);
        let mut c = GroundCell::default();
        for k in 1..=1024 {
            let swe = 0.0001 + k as f64 * 1e-7;
            let boundary = -dt * air.heat() / (swe * 2_100_000.);
            for delta in -3..=3 {
                let t = f64::from_bits((boundary.to_bits() as i64 + delta) as u64);
                c.env.snow_swe = swe;
                c.env.snow_depth = swe / 0.15;
                c.env.snow_temp_c = t;
                let mut next = c.env;
                let ex = oxel_hydro::advance_column(&mut next, f, dt);
                let enters = air.enters_phase(swe, t, dt);
                // It gets there a little before, as colder snow takes up more heat.
                assert!(enters || ex.melt_m == 0., "swe={swe:e} T={t:e}");
                assert!(!enters || next.snow_temp_c == 0., "swe={swe:e} T={t:e}");
            }
        }
    }
    #[test]
    fn extreme_patch_keys_stay_outside_the_flume() {
        let site = Site::divide(Scenario::DamBreak, 42);
        for k in [i128::MAX, i128::MIN, 1 << 124, -(1 << 124)] {
            assert!(site.standing_water([0, k]));
            assert!(site.standing_water([k, 0]));
        }
    }
}

#[cfg(test)]
mod tests;
