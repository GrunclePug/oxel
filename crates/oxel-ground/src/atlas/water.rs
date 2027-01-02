//! Water uses the same levels of the same column store on both sides of
//! a change of pitch. The camera never participates in physical demand.
use super::{Atlas, CellMask, Key, Patch, SIDE, TILE, distance};
/// A one-tile transition between pitch changes. Work in tile-relative
/// metres so that a distant chart origin cannot round away a boundary.
pub(super) fn pitch(away: i128, reach: f64, current: usize, widest: usize) -> usize {
    // The fixed observer case of oxel_chunks::Settings::demand. The
    // engine need not load a chunk store to run a single tank.
    (0..widest)
        .find(|&level| {
            let margin = if current <= level { 0.5 * TILE } else { 0. };
            away as f64 * TILE <= reach + level as f64 * TILE + margin
        })
        .unwrap_or(widest)
}

impl Atlas {
    /// Switching off can happen between pictures with no intervening tick.
    /// After this last revision the mesh can stop following archived drag.
    pub(crate) fn stop_currents(&mut self) {
        self.serial += 1;
        let retired = self.retired.get_mut().expect("the stamp lock is sound");
        for key in std::mem::take(&mut self.drifts).keys() {
            retired.insert(key, self.serial);
        }
    }

    pub(super) fn away(&self, key: Key) -> i128 {
        std::iter::once(self.driver)
            .chain(self.focus)
            .chain(self.centres.iter().copied())
            .map(|c| distance(key, c))
            .min()
            .expect("the simulation has a centre")
    }

    /// Keep cut walls, contact, moving solids and local discharges fine.
    /// A cut coarse face would change the area of a closed tank.
    pub(super) fn fit_box(&mut self) {
        if self.site.is_fine() {
            return;
        }
        let Some([lo, hi]) = self.site.corners() else {
            return;
        };
        for k in 0..self.patches.len() {
            let t = &self.patches[k];
            // Loose material can cross a face or a corner in the first
            // step, before the receiver itself has been marked moving.
            let receives = || {
                (-1..=1).any(|x| {
                    (-1..=1).any(|z| {
                        self.ids
                            .get(&super::add(t.key, x, z))
                            .is_some_and(|&i| self.patches[i].needs_rim())
                    })
                })
            };
            let level = match self.water_reach {
                Some(reach)
                    if t.can_widen()
                        && !receives()
                        && !t.covered.any()
                        && (0..2).all(|a| {
                            let x = t.key[a] * SIDE as i128;
                            let first = lo.cell[a] + i128::from(lo.local[2 * a] > 0.);
                            x >= first && x + SIDE as i128 <= hi.cell[a]
                        })
                        && !self
                            .held
                            .iter()
                            .chain(&self.guests)
                            .chain(&self.dug)
                            .any(|&p| distance(p, t.key) <= 1) =>
                {
                    pitch(self.away(t.key), reach, t.level, 3)
                }
                _ => 0,
            };
            self.patches[k].new_rim = false;
            if level != self.patches[k].level {
                let t = &mut self.patches[k];
                t.adapt(level);
                t.comes(self.serial);
                t.shows.mark(self.serial, CellMask::ALL);
                self.geometry += 1;
                self.refreshed += t.data.len();
            }
        }
    }
}
impl Patch {
    /// A pulse on a guard can die before it reaches the opposite face.
    /// Give the tile back even when the last source sums were cached.
    pub(crate) fn rest_for(&mut self, dt: f64, disturbed: bool) -> bool {
        let before = self.calm;
        self.calm = if disturbed { 0. } else { before + dt };
        before < Self::AWAKE && self.calm >= Self::AWAKE && self.front > 0. && self.front < TILE
    }

    pub(super) fn reaches(&self, x: i128, z: i128) -> bool {
        let near = |d, k| match d {
            -1 => k < 2,
            1 => k >= SIDE - 2,
            _ => true,
        };
        self.released
            .iter()
            .enumerate()
            .any(|(i, &moves)| moves && near(x, i % SIDE) && near(z, i / SIDE))
    }

    fn needs_rim(&self) -> bool {
        self.contacted
            || self.soil_active
            || self.snow_active
            || self.hosts
            || self.draining
            || self.film.any()
            || self.wake.is_some()
            || self.split.is_some()
    }

    pub(super) fn can_widen(&self) -> bool {
        self.wet && !self.needs_rim()
    }

    /// From here on only coarse momentum decays. Retaining the old
    /// shear as an additive residual would eventually reverse the
    /// current in some child cells. Zero the *contrast* once. The
    /// parent still carries all the depth-weighted momentum.
    pub(crate) fn coast(&mut self) {
        for tier in &mut self.finer {
            for cells in [&mut tier.pixels, &mut tier.mean] {
                if cells
                    .iter()
                    .any(|c| c.env.water.vx != 0. || c.env.water.vz != 0.)
                {
                    for c in cells.iter_mut() {
                        c.env.water.vx = 0.;
                        c.env.water.vz = 0.;
                    }
                }
            }
        }
    }
}

/// Below visible relief, the last spatial average of the wake is its
/// depth-weighted velocity. The ordinary archive stores all the stocks.
/// Keep this moment separately so viewing an inactive tile never changes
/// when or how often the drag is integrated.
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(crate) struct Drift {
    at: f64,
    speed: [f64; 2],
}

impl Drift {
    pub(super) fn of(t: &Patch, at: f64) -> Option<Self> {
        let mut q = [0.; 2];
        let mut depth = 0.;
        for c in &t.data {
            let w = &c.env.water;
            depth += w.depth;
            q[0] += w.depth * w.vx;
            q[1] += w.depth * w.vz;
        }
        (depth > 0. && q != [0.; 2]).then(|| Self {
            at: at - t.pace.trail.drag,
            speed: q.map(|v| v / depth),
        })
    }

    pub(super) fn apply(self, c: &mut super::GroundCell, now: f64) {
        let [u, v] = self.speed;
        let scale = oxel_hydro::bed_velocity_factor(
            c.env.water.depth,
            c.env.roughness(),
            u,
            v,
            (now - self.at).max(0.),
        );
        let w = &mut c.env.water;
        (w.vx, w.vz) = (u * scale, v * scale);
    }

    pub(super) fn resume(self, t: &mut Patch, now: f64, serial: u64) {
        for c in &mut t.data {
            self.apply(c, now);
        }
        t.pace.trail.free = true;
        t.coast();
        // The disk holds the resting columns. Until their detail arrives,
        // this preview owns the only copy of the resumed momentum.
        t.touch_water(serial, CellMask::ALL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lake(_: [f64; 2]) -> crate::Column {
        crate::Column {
            height: -1.,
            water_level: Some(0.),
            ..Default::default()
        }
    }

    #[test]
    fn a_tile_gives_back_flow_load_and_ice_after_a_flood() {
        use crate::Location;
        let mut world = crate::Domain::new_box(lake, [[0.; 2], [12. * TILE, TILE]]);
        let mut map = &mut world.bed.map;
        let key = [8, 0];
        let driver = Location::new(8.5 * TILE, 0., TILE / 2.);
        map.activate_around(driver);
        let k = map.ids[&key];
        let t = &mut map.patches[k];
        for (i, c) in t.data.iter_mut().enumerate() {
            c.env.snow_swe = if i % SIDE < SIDE / 2 { 0.01 } else { 0. };
            c.env.snow_temp_c = -2. - (i % 3) as f64;
            let w = &mut c.env.water;
            w.cargo[5] = 0.001;
            w.vx = 0.3;
            w.vz = -0.1;
        }
        let totals = |t: &Patch| {
            let mut total = [0.; 6];
            for c in &t.data {
                let w = &c.env.water;
                for (s, v) in total.iter_mut().zip([
                    w.depth,
                    w.depth * w.vx,
                    w.depth * w.vz,
                    w.cargo[5],
                    c.env.snow_swe,
                    c.env.snow_swe * c.env.snow_temp_c,
                ]) {
                    *s += t.area() * v;
                }
            }
            total
        };
        let start = totals(t);
        world.set_water_reach(Some(TILE));
        map = &mut world.bed.map;
        map.activate_around(Location::ZERO);
        let t = &mut map.patches[k];
        assert_eq!(t.level, 3);
        let close = |a: [f64; 6], b: [f64; 6]| {
            for (x, y) in a.into_iter().zip(b) {
                assert!((x - y).abs() < 1e-12, "{x} became {y}");
            }
        };
        close(start, totals(t));
        for c in &mut t.data {
            let w = &mut c.env.water;
            w.depth += 0.2;
            w.vx += 0.1;
            w.vz -= 0.2;
            w.cargo[5] += 0.002;
            if c.env.snow_swe > 0. {
                c.env.snow_temp_c -= 1.;
            }
        }
        t.touch(2);
        let after = totals(t);
        map.activate_around(driver);
        assert_eq!(map.patches[k].level, 0);
        close(after, totals(&map.patches[k]));
        map.activate_around(Location::ZERO);
        world.set_water_reach(None);
        world.bed.map.activate_around(Location::ZERO);
        assert_eq!(world.bed.map.patches[k].level, 0);
        close(after, totals(&world.bed.map.patches[k]));
    }

    #[test]
    fn an_archived_current_coasts_until_the_next_contact() {
        use crate::{Domain, Location};
        let mut world = Domain::new_empty(lake);
        let map = &mut world.bed.map;
        let key = [0, 0];
        let k = map.ensure(key, 0);
        let t = &mut map.patches[k];
        t.pace.trail.free = true;
        t.pace.trail.drag = 0.125;
        t.calm = Patch::AWAKE;
        for c in &mut t.data {
            c.env.water.vx = 0.04;
            c.env.water.vz = -0.03;
        }
        t.touch(1);
        let rough = t.data[0].env.roughness();
        map.activate_around(Location::new(40. * TILE, 0., 0.));
        assert!(!map.ids.contains_key(&key));
        // The tile is off the grid when the server saves. The new
        // process must pay the pending fraction of a drag step too.
        let mut loaded = Domain::new_empty(lake);
        loaded.restore(&world.checkpoint().unwrap()).unwrap();
        let map = &mut loaded.bed.map;
        map.now += 10.;
        let scale = oxel_hydro::bed_velocity_factor(1., rough, 0.04, -0.03, 10.125);
        let expected = [0.04 * scale, -0.03 * scale];
        let check = |map: &Atlas| {
            let w = map.full([0, 0]).env.water;
            assert!((w.vx - expected[0]).abs() < 1e-12);
            assert!((w.vz - expected[1]).abs() < 1e-12);
        };
        check(map);
        map.ensure(key, 0);
        check(map);
        assert!(map.drifts.is_empty());
    }
}
