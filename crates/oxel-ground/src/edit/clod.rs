//! Soil that something takes out of the ground and may lay back elsewhere: the
//! plate of a tree that tips over, or the load of a shovel. While it is out, its
//! holder answers for it, so [`Diagnostics`](crate::Diagnostics) counts it as an
//! edit.
use super::{Stocks, cells, expel_excess_pores};
use crate::{Land, Location, TerrainSample, atlas::leaf::Spot, ground::GroundCell};
use oxel_soil::{BULK_DENSITY, Layer};

/// What is out of the ground, in m³.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Clod {
    /// Gravel, sand, dirt and mud, as loose as in the ground.
    pub soil: [f64; 4],
    /// Water in its pores.
    pub water: f64,
    /// Moisture of the soil itself, 0 to 1.
    pub moisture: f64,
    /// Shares of its top that grass, straw, moss and litter covered.
    pub turf: [f64; 4],
}
impl Clod {
    /// kg.
    pub fn mass(&self) -> f64 {
        self.soil
            .iter()
            .zip(BULK_DENSITY)
            .map(|(v, d)| v * d)
            .sum::<f64>()
            + 1000. * self.water
    }
    /// Take a share of it, from 0 to 1.
    pub fn split(&mut self, share: f64) -> Self {
        let share = share.clamp(0., 1.);
        let part = Self {
            soil: self.soil.map(|v| v * share),
            water: self.water * share,
            ..*self
        };
        self.soil = std::array::from_fn(|j| self.soil[j] - part.soil[j]);
        self.water -= part.water;
        part
    }
}

impl Land {
    /// The ground as it was before anything happened to it.
    pub fn virgin(&self, at: Location) -> TerrainSample {
        self.0.map.site.initial(at.cell).surface()
    }
    /// What [`Land::soil_at`] would have said before anything happened there.
    pub fn virgin_soil(&self, at: Location) -> oxel_soil::Profile {
        self.0.map.site.initial(at.cell).profile()
    }
    /// Take out a bowl of soil: `depth` in its middle, nothing at `radius`. What
    /// lies deeper than the loose soil stays. Snow sinks into the pit.
    pub fn lift(&mut self, at: Location, radius: f64, depth: f64) -> Clod {
        self.lift_where(at, radius, depth, |_, _| true)
    }
    /// The same for a part of it: those cells whose way from the middle along X and Z, m,
    /// `holds` says yes to. Taken in parts that do not overlap, it is the same clod.
    pub fn lift_where(
        &mut self,
        at: Location,
        radius: f64,
        depth: f64,
        holds: impl Fn(f64, f64) -> bool,
    ) -> Clod {
        let mut out = Clod::default();
        let (mut moist, mut top) = (0., 0.);
        self.reshape(at, radius, |cell, area, share, [x, z]| {
            if !holds(x, z) {
                return false;
            }
            let far = x.hypot(z) / radius;
            let whole = cell.layer.depth();
            let cut = (share * depth * (1. - far * far).max(0.)).min(whole);
            if cut <= 0. || cut.is_nan() {
                return false;
            }
            let part = cut / whole;
            // What grew there went along.
            top += area * share;
            for (v, t) in out.turf.iter_mut().zip(cell.turf) {
                *v += t * area * share;
            }
            cell.tear(cut);
            for (v, s) in out.soil.iter_mut().zip(cell.layer.soil) {
                *v += s * part * area;
            }
            out.water += cell.env.pore_water * part * area;
            moist += cell.layer.moisture * cut * area;
            if part < 1. {
                cell.layer.soil = cell.layer.soil.map(|s| s * (1. - part));
                cell.layer.travel[1] -= cut;
                cell.env.pore_water *= 1. - part;
            } else {
                cell.layer = Layer {
                    bed: cell.layer.bed,
                    ..Layer::default()
                };
                cell.env.pore_water = 0.;
            }
            true
        });
        let volume: f64 = out.soil.iter().sum();
        out.moisture = if volume > 0. {
            (moist / volume).min(1.)
        } else {
            0.
        };
        out.turf = out.turf.map(|t| if top > 0. { t / top } else { 0. });
        out
    }
    /// Lay it on the ground, evenly within `radius`. It buries what grows there.
    pub fn lay(&mut self, clod: Clod, at: Location, radius: f64) {
        self.lay_as(clod, at, radius, |_| 1., false);
    }
    /// Lay it into the pit that [`Land::lift`] left there, with what grew on it on top.
    pub fn lay_back(&mut self, clod: Clod, at: Location, radius: f64) {
        self.lay_as(clod, at, radius, |far| (1. - far * far).max(0.), true);
    }
    /// `high` says how thick it lies at a share of the radius, over what it is in the middle.
    fn lay_as(
        &mut self,
        clod: Clod,
        at: Location,
        radius: f64,
        high: impl Fn(f64) -> f64,
        grows: bool,
    ) {
        let part = |share: f64, [x, z]: [f64; 2]| share * high(x.hypot(z) / radius);
        let mut all = 0.;
        self.reshape(at, radius, |_, area, share, way| {
            all += area * part(share, way);
            false
        });
        if all <= 0. || all.is_nan() {
            return;
        }
        let volume: f64 = clod.soil.iter().sum();
        self.reshape(at, radius, |cell, _, share, way| {
            let travel = cell.layer.travel;
            let whole = share;
            let share = part(share, way);
            if grows {
                for (own, new) in cell.turf.iter_mut().zip(clod.turf) {
                    *own = own.max(new * whole);
                }
            } else {
                cell.tear(volume * share / all);
            }
            cell.layer.deposit_moist(
                clod.soil.map(|v| v * share / all),
                1.,
                [0.; 2],
                travel,
                clod.moisture,
            );
            cell.env.pore_water += clod.water * share / all;
            true
        });
    }
    /// Change the cells of a disk: what `change` gets is the cell, its area, the
    /// share of it in the disk and its way from the middle along X and Z, m. It says
    /// whether it changed anything.
    fn reshape(
        &mut self,
        at: Location,
        radius: f64,
        mut change: impl FnMut(&mut GroundCell, f64, f64, [f64; 2]) -> bool,
    ) {
        let bed = &mut self.0;
        if !(radius > 0. && radius.is_finite() && at.local.iter().all(|v| v.is_finite())) {
            return;
        }
        let reach = cells(&mut bed.map, at.translated([0.; 3]), radius, true);
        let serial = bed.map.serial;
        for &(key, x, z, share) in &reach.cells {
            let Spot { sheet, cell: i } = reach.spot(&bed.map, key);
            let tile = bed.map.sheet_mut(sheet);
            let area = tile.area();
            let cell = &mut tile.data[i];
            let before = Stocks::of(cell);
            let was = cell.layer.depth();
            if change(cell, area, share, [x, z]) {
                let rose = cell.layer.depth() - was;
                if rose > 0. {
                    tile.rubble.breaks(i, cell.layer.height(), rose);
                }
                expel_excess_pores(cell, &mut tile.wet);
                cell.sync();
                Stocks::record_delta(before, Stocks::of(cell), area, &mut bed.trace);
                tile.touch_cell(serial, i);
                tile.disturb(i);
            }
        }
        reach.close(&mut bed.map);
    }
    /// Book an impulse on the ground that does not deform it, such as the pull
    /// of roots, in N s.
    pub fn anchor(&mut self, impulse: [f64; 3]) {
        for (sum, j) in self.0.trace.ground_impulse_ns.iter_mut().zip(impulse) {
            *sum += j;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Column, Domain,
        systems::{Io, Next, Span, Step},
    };
    use std::sync::{Arc, Mutex};

    /// What comes out is what the ground lost, and laid back nothing is missing.
    #[test]
    fn a_clod_takes_its_minerals_along() {
        let soil = |_: [f64; 2]| Column {
            soil: [0.1, 0.5, 0.3, 0.1],
            turf: [0., 0., 0.6, 0.],
            ..Column::default()
        };
        let mut world = Domain::new_empty(soil);
        let (at, port) = (Location::new(4., 0., 4.), world.ground());
        let clod = Arc::new(Mutex::new(Clod::default()));
        let held = clod.clone();
        let mut tick = 0;
        world.graph_mut().add("spade", Step::new(0), |w| {
            w.rank(Domain::MEET);
            let land = w.writes(&port);
            move |io: &Io, _: Span| {
                let (mut land, mut clod) = (io.write(&land), held.lock().unwrap());
                match tick {
                    0 => *clod = land.lift(at, 1.2, 0.6),
                    3 | 4 => land.lay(
                        clod.split(if tick == 3 { 0.3 } else { 1. }),
                        Location::new(5., 0., 4.),
                        0.7,
                    ),
                    _ => (),
                }
                tick += 1;
                Next::Again
            }
        });
        world.step_empty(1. / 60., at);
        let out = *clod.lock().unwrap();
        // Half of a cylinder.
        let volume: f64 = out.soil.iter().sum();
        assert!(
            (volume / (0.5 * std::f64::consts::PI * 1.2 * 1.2 * 0.6) - 1.).abs() < 0.05,
            "{volume}"
        );
        let near = |a: [f64; 4], b: [f64; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9);
        let gone = world.inventory().minerals_m3;
        assert!(near(gone, out.soil.map(|v| -v)), "{gone:?} {out:?}");
        assert!(near(world.diagnostics().edit_minerals_m3, gone));
        // No moss is left in the pit, and beside it all of it.
        let moss = |x: f64| world.sample(Location::new(x, 0., 4.)).turf[2];
        assert!(
            moss(4.) < 0.01 && moss(6.) > 0.55,
            "{} {}",
            moss(4.),
            moss(6.)
        );
        world.step_empty(0.1, at);
        assert!(clod.lock().unwrap().mass() == 0.);
        let rest = world.inventory().minerals_m3;
        assert!(near(rest, [0.; 4]), "{rest:?}");
    }
    /// A plate that rocks back into its pit leaves the ground as it was, with its moss.
    #[test]
    fn a_clod_goes_back_with_what_grows_on_it() {
        let soil = |_: [f64; 2]| Column {
            soil: [0.1, 0.5, 0.3, 0.1],
            turf: [0., 0., 0.6, 0.],
            ..Column::default()
        };
        let mut world = Domain::new_empty(soil);
        let (at, port) = (Location::new(4., 0., 4.), world.ground());
        let look = |world: &Domain, x: f64| {
            let s = world.sample(Location::new(x, 0., 4.));
            [s.height, s.turf[2]]
        };
        let places = [4., 4.3, 4.7, 5., 5.5];
        let was = places.map(|x| look(&world, x));
        let mut clod = Clod::default();
        let mut tick = 0;
        world.graph_mut().add("spade", Step::new(0), |w| {
            w.rank(Domain::MEET);
            let land = w.writes(&port);
            move |io: &Io, _: Span| {
                let mut land = io.write(&land);
                match tick {
                    0 => clod = land.lift(at, 1.2, 0.6),
                    2 => land.lay_back(std::mem::take(&mut clod), at, 1.2),
                    _ => (),
                }
                tick += 1;
                Next::Again
            }
        });
        world.step_empty(1. / 60., at);
        let [low, bare] = look(&world, 4.);
        assert!(low < was[0][0] - 0.4 && bare < 0.01, "{low} {bare}");
        (0..3).for_each(|_| world.step_empty(1. / 60., at));
        for (x, [height, moss]) in places.into_iter().zip(was) {
            let [now, green] = look(&world, x);
            assert!(
                (now - height).abs() < 0.03 && (green - moss).abs() < 0.05,
                "at {x} m: {now} for {height}, moss {green} for {moss}"
            );
        }
    }
}
