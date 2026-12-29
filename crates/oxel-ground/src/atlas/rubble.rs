//! The top of a column of soil that has come loose and runs over the rest.
use super::{CellMask, Patch};
use oxel_soil::{LODGED_M, fade};

/// By column, how much of its top has broken off and not come to lie yet, in m.
///
/// What runs has all momentum of its column. A trace of soil would run off with
/// it at any speed, up to that of light and beyond. So nothing runs that is no
/// more than what lodges in the hollows of rough ground: until enough of it has
/// come together it is one with its column, and so is the momentum. Whoever
/// reads a depth here gets one that can run, or none.
///
/// What ran or was poured does not grow together with the ground when it stops. So the
/// second row has by column the height above which it is broken soil, which lies at the
/// slope of a heap, while a cut into the ground below stands by its cohesion. Digging
/// deeper than that brings the ground to light.
///
/// The third row is how a column stood when it was last let go for being too steep. If it
/// still stands like that, then its neighbours hold it.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Rubble(
    pub(super) Vec<f64>,
    pub(super) Vec<f64>,
    pub(super) Vec<Stand>,
);
/// How steeply a column stands, how steep its soil can lie, how deep that is, and how much
/// of it came loose, m.
#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Stand {
    pub steep: f32,
    pub rest: f32,
    pub deep: f32,
    pub loose: f32,
}

impl Rubble {
    #[cfg(feature = "store")]
    pub(crate) fn memory_bytes(&self) -> usize {
        self.0.len() * std::mem::size_of::<f64>()
            + self.1.len() * std::mem::size_of::<f64>()
            + self.2.len() * std::mem::size_of::<Stand>()
    }
    pub(super) fn fits(&self, count: usize) -> bool {
        self.0.len() == count && self.1.len() == count && self.2.len() == count
    }
    pub fn new(cells: usize) -> Self {
        Self(
            vec![0.; cells],
            vec![f64::INFINITY; cells],
            vec![Stand::default(); cells],
        )
    }
    /// Bit-for-bit equality check used to verify read-only worker halo patches.
    pub(crate) fn eq_bits(&self, other: &Self) -> bool {
        self.0.len() == other.0.len()
            && self.1.len() == other.1.len()
            && self.2.len() == other.2.len()
            && self
                .0
                .iter()
                .zip(&other.0)
                .all(|(a, b)| a.to_bits() == b.to_bits())
            && self
                .1
                .iter()
                .zip(&other.1)
                .all(|(a, b)| a.to_bits() == b.to_bits())
            && self.2.iter().zip(&other.2).all(|(a, b)| {
                a.steep.to_bits() == b.steep.to_bits()
                    && a.rest.to_bits() == b.rest.to_bits()
                    && a.deep.to_bits() == b.deep.to_bits()
                    && a.loose.to_bits() == b.loose.to_bits()
            })
    }
    /// The upper `deep` metres of a column that is so high are broken from now on.
    #[inline]
    pub fn breaks(&mut self, i: usize, high: f64, deep: f64) {
        let ground = &mut self.1[i];
        let was = if *ground < high { *ground } else { high };
        *ground = was.min(high - deep.max(0.));
    }
    /// How much of the top of a column that is so high is broken soil.
    #[inline]
    pub fn broken(&self, i: usize, high: f64) -> f64 {
        (high - self.1[i]).max(0.)
    }
    /// Whether a column that stands like this was let go before and stayed.
    #[inline]
    pub fn stayed(&self, i: usize, now: Stand) -> bool {
        let was = self.2[i];
        now.steep <= 1.01 * was.steep
            && now.rest >= 0.99 * was.rest
            && now.loose <= 1.01 * was.loose
            && (now.deep - was.deep).abs() < 1e-3
    }
    #[inline]
    pub fn tries(&mut self, i: usize, now: Stand) {
        self.2[i] = now;
    }
    /// The height of the ground that is not broken, from cells that cover the same place. Of
    /// several it is the lowest, or the edge of a heap would become firm ground.
    pub fn grows_from(&mut self, other: &Self, pairs: impl Iterator<Item = [usize; 2]>) {
        let mut fresh = vec![true; self.1.len()];
        for [from, to] in pairs {
            let ground = other.1[from];
            self.1[to] = if std::mem::take(&mut fresh[to]) {
                ground
            } else {
                self.1[to].min(ground)
            };
        }
    }
    /// How deep the top runs. None where the column stands or moves as a whole.
    #[inline]
    pub fn runs(&self, i: usize) -> f64 {
        if self.0[i] > LODGED_M { self.0[i] } else { 0. }
    }
    /// The column stands from now on, or moves as a whole.
    #[inline]
    pub fn stop(&mut self, i: usize) {
        self.0[i] = 0.;
    }
    pub fn stop_all(&mut self) {
        self.0.fill(0.);
    }
    /// So much of the top is loose from now on.
    #[inline]
    pub fn set(&mut self, i: usize, depth: f64) {
        self.0[i] = depth.max(0.);
    }
    /// So much came to what is loose already.
    #[inline]
    pub fn add(&mut self, i: usize, depth: f64) {
        self.set(i, self.0[i] + depth);
    }
    /// The same for the cells of another level of a tile, by the fine cells of both.
    pub fn at_level(&self, cells: usize, pairs: impl Iterator<Item = [usize; 2]>) -> Self {
        let mut out = Self::new(cells);
        for [from, to] in pairs {
            out.0[to] = out.0[to].max(self.0[from]);
        }
        out
    }
}

impl Patch {
    /// Let the memory of the loads in some cells fade for a while.
    pub fn fade(&mut self, cells: CellMask, dt: f64) {
        // Cells of another size do not say where a load came.
        let news = std::mem::take(&mut self.fresh.loads);
        self.loads = if self.level == 0 {
            self.loads.or(news)
        } else {
            CellMask::ALL
        };
        let active = self.loads.and(cells);
        if active.any() {
            let data = &mut *self.data;
            for i in active.iter() {
                let layer = &mut data[i].layer;
                fade(layer, dt);
                if layer.confinement > 0. {
                    self.fading = true;
                } else {
                    self.loads.clear(i);
                }
            }
        }
        let forgot = |i: &usize| self.data[*i].layer.confinement > 0. && !self.loads.contains(*i);
        debug_assert_eq!(
            cells.iter().find(forgot),
            None,
            "nobody told of a load in {:?}",
            self.key
        );
    }
    /// Soil that was put on a column, so many metres of it, lies there as rubble.
    /// It keeps the momentum of the column up to a walking pace.
    pub fn heap(&mut self, i: usize, added: f64) {
        let whole = self.data[i].layer.depth();
        if whole <= 0. || added <= 0. {
            return;
        }
        let ran = self.rubble.runs(i) > 0.;
        self.rubble.set(i, (self.rubble.0[i] + added).min(whole));
        self.rubble.breaks(i, self.data[i].layer.height(), added);
        if !ran {
            self.slow_rubble(i, 1.);
        }
        self.disturb(i);
    }
    /// How fast the rubble on a column runs [m/s].
    pub fn rubble_speed(&self, i: usize) -> f64 {
        let (layer, deep) = (&self.data[i].layer, self.rubble.runs(i));
        if deep > 0. {
            layer.velocity[0].hypot(layer.velocity[1]) * (layer.depth() / deep).max(1.)
        } else {
            0.
        }
    }
    /// Let what is loose on a column run no faster than that.
    pub fn slow_rubble(&mut self, i: usize, most: f64) {
        let (layer, deep) = (&mut self.data[i].layer, self.rubble.0[i]);
        let speed = layer.velocity[0].hypot(layer.velocity[1]) * (layer.depth() / deep).max(1.);
        if deep > 0. && speed > most {
            layer.velocity = layer.velocity.map(|v| v * (most / speed));
        }
    }
    /// The top of a column has come loose, down to a depth in m.
    pub fn loosen(&mut self, i: usize, depth: f64) {
        let layer = &mut self.data[i].layer;
        let whole = layer.depth();
        if whole <= 0. || depth <= 0. {
            return;
        }
        if self.rubble.runs(i) <= 0. {
            // What a tyre gave the whole column stays with the part that comes loose.
            let share = (depth / whole).min(1.);
            layer.velocity = layer.velocity.map(|v| v * share);
        }
        self.rubble.set(i, self.rubble.0[i].max(depth).min(whole));
        self.rubble
            .breaks(i, self.data[i].layer.height(), self.rubble.0[i]);
        self.disturb(i);
    }
    /// Take over what runs in the cell above, `j` of `tile`, for the finer cells of
    /// `square`. It has got `pushed` since the last time.
    pub(super) fn follow_rubble(
        &mut self,
        tile: &Self,
        j: usize,
        pushed: bool,
        square: impl Iterator<Item = usize>,
    ) {
        let deep = tile.rubble.runs(j);
        for i in square {
            if deep > 0. {
                let layer = &self.data[i].layer;
                self.rubble
                    .set(i, self.rubble.0[i].max(deep.min(layer.depth())));
                self.rubble.breaks(i, layer.height(), self.rubble.0[i]);
            } else if pushed {
                // The column above moves as a whole, and so do these. What lay on
                // them loosely would run off with the momentum of all of it.
                self.rubble.stop(i);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::divide::Scenario;
    use crate::{Column, Controls, Domain, Location, atlas::Atlas};

    /// Speeds in m/s of all rubble, by what lies on the column in m.
    fn fastest(map: &Atlas) -> f64 {
        let all = map.patches.iter().chain(&map.leaves);
        all.flat_map(|t| (0..t.data.len()).map(|i| t.rubble_speed(i)))
            .fold(0., f64::max)
    }

    #[test]
    fn a_trace_on_finer_cells_does_not_run_off_with_what_a_wheel_gave_the_column() {
        // A wheel in mud drags cells of 0.14 m along. A trace that was left on one
        // of the finer cells under them got all the momentum of its column.
        for trace in [1e-20, 1e-9, 1e-5, 1e-3] {
            let mud = |_: [f64; 2]| Column {
                soil: [0., 0., 0.3, 0.],
                moisture: 0.5,
                ..Default::default()
            };
            let mut w = Domain::new_box(mud, [[-0.7; 2], [0.7; 2]]);
            let at = Location::new(0.1, 0., 0.1);
            let map = &mut w.bed.map;
            map.refine([map.split.leaf(at.cell)]);
            let spot = map.open(at).unwrap();
            let leaf = spot.sheet - map.patches.len();
            for i in 0..map.leaves[leaf].data.len() {
                map.leaves[leaf].rubble.set(i, trace);
            }
            let (t, j) = map.index(at.cell).unwrap();
            let serial = map.serial;
            let tile = &mut map.patches[t];
            tile.data[j].layer.velocity = [0., 2.];
            tile.rubble.stop(j);
            tile.touch_cell(serial, j);
            tile.disturb(j);
            map.hand_down(leaf);
            assert_eq!(fastest(map), 0., "{trace} m ran off");
            assert_eq!(
                map.leaves[leaf].data[spot.cell].layer.velocity,
                [0., 2.],
                "the column has it"
            );
            w.step_empty(1. / 60., at);
            let d = w.diagnostics();
            assert!(
                d.cut_steps == 0 && d.soil_steps < 10,
                "{} steps",
                d.soil_steps
            );
            assert!(
                fastest(&w.bed.map) < 3.,
                "{trace} m of rubble at {} m/s",
                fastest(&w.bed.map)
            );
        }
    }

    #[test]
    fn no_soil_runs_away_under_a_pickup_at_full_throttle() {
        for site in [Scenario::MudBog, Scenario::Rollover] {
            let mut w = crate::divide::open(site, 42);
            w.set_weather(1e-6, 4., false);
            for tick in 0..400 {
                let steer = [0.5, -0.5][tick / 60 % 2];
                w.step(
                    1. / 60.,
                    Controls {
                        throttle: 1.,
                        steer,
                        ..Default::default()
                    },
                );
                let (d, speed) = (w.diagnostics(), fastest(&w.bed.map));
                assert!(
                    d.cut_steps == 0 && speed < 60.,
                    "{site:?}, tick {tick}: {speed} m/s, {} steps",
                    d.soil_steps
                );
            }
        }
    }
}
