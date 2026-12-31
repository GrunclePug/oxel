//! A distant wheel presses one solver cell, never a raster of the tread.
//! No soil or snow leaves that cell. A near wheel can resolve the two
//! shoulders of a rut and the loose matter that flies over them.
use super::{CELL, Contact, Coupling, Load, Press, sound};
use crate::{archive::Track, atlas::Key};

/// One pressure solve per coarse cell. Keep both footprint and swept area:
/// two wheels sharing a cell do not get a second interval of settlement.
#[derive(Default)]
pub(super) struct Batch {
    index: crate::atlas::KeyMap<usize>,
    cells: Vec<Print>,
}

struct Print {
    first: Patch,
    others: Vec<Patch>,
    level: usize,
    change: Track,
    wet: u64,
}

#[derive(Clone, Copy)]
struct Patch {
    at: Key,
    load: Load,
    coverage: f64,
}

impl Patch {
    /// All of the force still bears when several patches cover more
    /// than a cell. Clip only area, retaining the integrated pressure.
    fn effective(self) -> (Load, f64) {
        let mut load = self.load;
        load.pressure *= self.coverage.max(1.);
        (load, self.coverage.min(1.))
    }

    fn include<T>(group: &mut Option<(T, Self)>, bed: T, other: Self) {
        let Some((_, current)) = group else {
            *group = Some((bed, other));
            return;
        };
        current.coverage += other.coverage;
        let share = other.coverage / current.coverage;
        let c = &mut current.load;
        let b = other.load;
        c.exposure += b.exposure;
        c.pressure += (b.pressure - c.pressure) * share;
        c.width += (b.width - c.width) * share;
        c.length += (b.length - c.length) * share;
        c.target_sinkage = match (c.target_sinkage, b.target_sinkage) {
            (Some(a), Some(b)) => Some(a + (b - a) * share),
            _ => None,
        };
    }
}

impl Coupling {
    /// A far request may find water or a drop after the scene planned
    /// its supports. Restore the same neighbourhood as a guest would
    /// have requested, before the first immersion test in this step.
    pub(super) fn support_on_return(&mut self, vehicle: &oxel_vehicle::Vehicle) {
        use crate::atlas::{add, tile};
        // A closed box is already fine up to its walls. Allocating a
        // neighbour outside them would open the box at that boundary.
        if self.map.site.walls().is_some() {
            return;
        }
        if let Some(log) = &self.wave_log {
            for wheel in &vehicle.wheels {
                let key = tile(self.origin.translated(wheel.position).cell);
                for x in -1..=1 {
                    for z in -1..=1 {
                        let id = add(key, x, z);
                        if !log.is_active_level0(id) {
                            self.map.note_outside();
                            return;
                        }
                    }
                }
            }
            self.wet_near = self.wet_around(tile(self.origin.translated(vehicle.position).cell));
            return;
        }
        for wheel in &vehicle.wheels {
            let key = tile(self.origin.translated(wheel.position).cell);
            for x in -1..=1 {
                for z in -1..=1 {
                    let id = add(key, x, z);
                    if self.map.ids.get(&id).is_none_or(|&i| {
                        let patch = &self.map.patches[i];
                        !patch.active || patch.level != 0
                    }) {
                        self.map.ensure(id, 0);
                        self.map.replan = true;
                    }
                }
            }
        }
        self.wet_near = self.wet_around(tile(self.origin.translated(vehicle.position).cell));
    }

    fn print(&self, c: Contact) -> Option<Print> {
        if !sound(&c) || c.width <= 0. || c.length <= 0. || !c.hub_speed.is_finite() {
            return None;
        }
        let at = self.origin.translated(c.point).cell;
        let level = self.map.index(at).map_or(Track::LEVEL, |(t, _)| {
            self.map.patches[t].level.max(Track::LEVEL)
        });
        let area = (CELL * (1 << level) as f64).powi(2);
        let footprint = c.width * c.length;
        Some(Print {
            level,
            first: Patch {
                at,
                coverage: footprint / area,
                load: Load {
                    pressure: c.normal_load / footprint,
                    width: c.width,
                    length: c.length,
                    exposure: c.width * c.hub_speed.abs() * c.dt / area,
                    target_sinkage: c.target_sinkage,
                    dt: c.dt,
                    ..Default::default()
                },
            },
            others: Vec::new(),
            change: Track::default(),
            wet: 0,
        })
    }

    pub(super) fn leave_track(&mut self, c: Contact) {
        let Some(mut print) = self.print(c) else {
            return;
        };
        self.press_cell(&mut print);
        self.count_contact(&c, Some(print.wet != 0));
        self.publish(&print);
    }

    pub(super) fn leave_tracks(&mut self, prints: &mut dyn Iterator<Item = (Contact, bool)>) {
        let mut batch = std::mem::take(&mut self.batch);
        batch.index.clear();
        batch.cells.clear();
        for (c, soft) in prints {
            if !soft {
                self.count_contact(&c, Some(false));
                continue;
            }
            let Some(p) = self.print(c) else { continue };
            self.count_contact(&c, Some(false));
            let key = p.first.at.map(|x| (x >> p.level) << p.level);
            let i = *batch.index.entry(key).or_insert(batch.cells.len());
            if i == batch.cells.len() {
                batch.cells.push(p);
            } else {
                batch.cells[i].others.push(p.first);
            }
        }
        // Read the starting bed in parallel. The hash table is only
        // an index. Publish in first-wheel order even with many workers.
        crate::workers::each(
            &mut batch.cells,
            oxel_vehicle::build::MOST_WHEELS,
            |_, p| self.press_cell(p),
        );
        for p in &batch.cells {
            self.trace.wet_contacts += p.wet;
            self.publish(p);
        }
        self.batch = batch;
    }

    fn press_cell(&self, print: &mut Print) {
        // At a snow edge one coarse cell can receive both kinds of
        // load. Take each law once and publish the two changes together.
        let mut snow = None;
        let mut soil = None;
        let time = self.map.now + self.elapsed;
        for p in std::iter::once(&print.first).chain(&print.others) {
            let cell = match self.map.index(p.at) {
                Some((t, i)) if self.map.patches[t].active => self.map.patches[t].data[i],
                _ => self.map.full(p.at),
            };
            if cell.env.water.depth > 0. && p.load.target_sinkage.is_some() {
                print.wet += 1;
            }
            if cell.env.snow_depth > 0.004 {
                let pack = cell
                    .env
                    .snow_with(time, &self.soil.snow_age, &self.soil.snow_bonds);
                Patch::include(&mut snow, pack, *p);
            } else if cell.asphalt <= 0.5 && cell.layer.depth() > 0. {
                Patch::include(&mut soil, cell.layer, *p);
            }
        }
        let mut change = Track {
            time,
            ..Default::default()
        };
        if let Some((mut pack, p)) = snow {
            let (load, covered) = p.effective();
            let load = Press {
                pascals: load.pressure,
                covered,
                width: load.width,
                passes: load.exposure / covered,
                dt: load.dt,
            };
            change.snow = pack.press_with(load, &self.soil.snow_press, &self.soil.snow_bonds);
        }
        if let Some((mut layer, p)) = soil {
            let area = (CELL * (1 << print.level) as f64).powi(2);
            let (mut load, covered) = p.effective();
            // Resolve a patch of the bed at tyre pressure, then retain only
            // the change of the cell mean. Spoil settles inside this cell.
            let before = layer.compaction;
            let before_firmness = layer.firmness;
            load.target_sinkage = self.marks.target_sinkage(
                &layer,
                load.target_sinkage,
                load.width,
                load.pressure,
                &self.soil,
            );
            let rut = layer.press_covered_with(load, area, 0., covered, &self.soil);
            change.passes = load.exposure;
            change.rut = rut.depth;
            change.packing = (layer.compaction - before).max(0.);
            change.firmness_drop = (before_firmness - layer.firmness).max(0.);
        }
        print.change = change;
    }

    fn publish(&mut self, print: &Print) {
        let change = print.change;
        if change.passes > 0. || change.rut > 0. || change.snow > 0. {
            self.map.track(print.first.at, change);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Column, Domain, Location, atlas::tile};
    use oxel_systems::ground::Ground;
    use oxel_vehicle::Road;

    #[test]
    fn a_distant_ford_has_water_on_the_first_full_step() {
        use oxel_vehicle::{Controls, Detail, Vehicle};
        let mut d = Domain::new_empty(crate::TestBed {
            material: crate::Material::Asphalt,
            water: 0.7,
            ..Default::default()
        });
        let mut v = Vehicle::default().put(400., 0., 0., &d.bed);
        let here = tile(d.bed.origin.translated(v.position).cell);
        assert!(!d.bed.wet_around(here));
        d.bed.guest = Some(here);
        v.step_at(Detail::Far, 1. / 60., Controls::default(), &mut d.bed);
        assert_eq!(v.detail(), Detail::Full);
        assert!(d.bed.wet_around(here));
        assert!(d.bed.trace.displaced_m3 > 0.);
    }

    #[test]
    fn fresh_snow_after_a_thaw_has_no_old_tracks() {
        use crate::sky::{Planet, Site, Sky, Spell};
        let mut d = Domain::new_empty(|_: [f64; 2]| Column {
            snow_depth: 0.08,
            snow_density: 150.,
            soil: [0., 0., 0.4, 0.],
            ..Default::default()
        });
        let day = 86400.;
        d.set_sky(
            Sky::new(
                Planet::earth(),
                Site::default(),
                180. * day,
                Spell::fair(0., 28.),
            ),
            1.,
        );
        let p = Location::at_cell(3202, 3202);
        let watched = Location::at_cell(-3202, 3202);
        d.bed.map.set_observers(&[watched]);
        d.bed.map.activate_around(Location::ZERO);
        for at in [p, watched] {
            d.bed.track(wheel(at.relative_to(d.bed.origin)));
            assert!(d.bed.map.full(at.cell).env.snow_pressed_m > 0.);
        }
        d.wait(2. * day);
        d.step_empty(1. / 60., Location::ZERO);
        for at in [p, watched] {
            assert_eq!(d.bed.map.full(at.cell).env.snow_swe, 0.);
        }
        d.set_spell(Spell {
            rain: 6. / 3600.,
            cloud: 1.,
            ..Spell::fair(0., -12.)
        });
        d.wait(day);
        d.step_empty(1. / 60., Location::ZERO);
        for at in [p, watched] {
            let e = d.bed.map.full(at.cell).env;
            assert!(e.snow_swe > 0.);
            assert_eq!(e.snow_pressed_m, 0.);
        }
    }

    #[test]
    fn paved_support_is_booked_without_loading_a_tile() {
        use oxel_vehicle::{Controls, Detail, Vehicle};
        let mut d = Domain::new_empty(crate::TestBed {
            material: crate::Material::Asphalt,
            ..Default::default()
        });
        let mut v = Vehicle::default().put(400., 0., 0., &d.bed);
        let n = d.bed.map.patches.len();
        let dt = 1. / 60.;
        v.step_at(
            Detail::Far,
            dt,
            Controls {
                brake: true,
                ..Default::default()
            },
            &mut d.bed,
        );
        assert_eq!(v.detail(), Detail::Far);
        assert_eq!(d.bed.map.patches.len(), n);
        for i in [0, 2] {
            assert!(d.bed.trace.ground_impulse_ns[i].abs() < 1e-8);
        }
        assert!((d.bed.trace.ground_impulse_ns[1] + v.mass() * v.gravity * dt).abs() < 1e-5);
    }

    #[test]
    fn a_closed_box_never_loads_neighbours_outside_its_walls() {
        let mut d = Domain::new_box(|_: [f64; 2]| Column::default(), [[-2., -3.], [2., 3.]]);
        let n = d.bed.map.patches.len();
        d.bed.support_on_return(&oxel_vehicle::Vehicle::default());
        assert_eq!(d.bed.map.patches.len(), n);
    }

    fn wheel(point: [f64; 3]) -> Contact {
        Contact {
            wheel: Some(4),
            point,
            normal: [0., 1., 0.],
            forward: [0., 0., 1.],
            impulse: [0., -100., -10.],
            normal_load: 6000.,
            pressure: 100_000.,
            width: 0.3,
            length: 0.2,
            hub_speed: 6.,
            target_sinkage: Some(0.04),
            dt: 1. / 60.,
            ..Default::default()
        }
    }

    #[test]
    fn traffic_sums_the_load_and_swept_area_once_per_cell() {
        let mut d = Domain::new_empty(crate::TestBed {
            material: crate::Material::Gravel,
            depth: 0.5,
            ..Default::default()
        });
        let b = &mut d.bed;
        let p = Location::at_cell(-1604, 3200).translated([CELL / 2., 0., CELL / 2.]);
        let first = wheel(p.relative_to(b.origin));
        let mut second = wheel(p.translated([crate::CELL, 0., 0.]).relative_to(b.origin));
        second.hub_speed = -3.;
        second.normal_load *= 2.;
        let next = p.translated([4. * crate::CELL, 0., 0.]);
        let third = wheel(next.relative_to(b.origin));
        // Six footprints cover more than one cell. Clipping coverage
        // must still retain all six passages, including reverse travel.
        let pair = [(first, true), (second, true)];
        let mut prints = pair.into_iter().cycle().take(6).chain([(third, true)]);
        b.tracks(&mut prints);
        assert_eq!(b.batch.cells.len(), 2);
        assert_eq!(b.trace.dry_contacts, 7);
        assert_eq!(b.trace.ground_impulse_ns, first.impulse.map(|j| 7. * j));
        let mut combined = None;
        let group = &b.batch.cells[0];
        for p in std::iter::once(&group.first).chain(&group.others) {
            Patch::include(&mut combined, (), *p);
        }
        let (_, load) = combined.expect("a pair of tyres");
        let (load, covered) = load.effective();
        assert_eq!(covered, 1.);
        assert!((load.pressure * covered * (4. * CELL).powi(2) - 54_000.).abs() < 1e-8);
        let unit = first.width * first.dt / (4. * crate::CELL).powi(2);
        assert!((b.map.full(p.cell).layer.passes - 27. * unit).abs() < 1e-12);
        assert!((b.map.full(next.cell).layer.passes - 6. * unit).abs() < 1e-12);
    }

    #[test]
    fn one_cell_at_a_snow_edge_keeps_both_reactions_in_either_order() {
        let run = |reverse| {
            let mut d = Domain::new_empty(|[x, _]: [f64; 2]| Column {
                soil: [0.5, 0., 0., 0.],
                snow_depth: if x < 3202. * CELL { 0.12 } else { 0. },
                steepest: 0.,
                ..Default::default()
            });
            let b = &mut d.bed;
            let a = Location::at_cell(3200, 3200).translated([CELL / 2., 0., CELL / 2.]);
            let c = a.translated([3. * CELL, 0., 0.]);
            let mut pair = [a, c].map(|p| (wheel(p.relative_to(b.origin)), true));
            if reverse {
                pair.reverse();
            }
            b.tracks(&mut pair.into_iter());
            assert_eq!(b.batch.cells.len(), 1);
            let snow = b.map.full(a.cell).env.snow_pressed_m;
            let passes = b.map.full(c.cell).layer.passes;
            assert!(snow > 0. && passes > 0.);
            [snow, passes]
        };
        assert_eq!(run(false), run(true));
    }

    #[test]
    fn repeated_ground_obeys_live_snow_parameters_and_edits() {
        let mut d = Domain::new_empty(crate::TestBed {
            material: crate::Material::Snow,
            depth: 0.12,
            snow_density: 260.,
            ..Default::default()
        });
        let p = Location::at_cell(3205, 3205).translated([CELL / 2., 0., CELL / 2.]);
        let at = p.relative_to(d.bed.origin);
        let [x, _, z] = at;
        let c = wheel(at);
        let read = |b: &Coupling| {
            let (s, _, height, work) = b.coarse(x, z, c.pressure, c.width);
            assert!((height - b.loaded(x, z, c.pressure, c.width)).abs() < 1e-10);
            assert!((work - b.loading(x, z, c.pressure, c.width)).abs() < 1e-8);
            [s.height, work]
        };
        let initial = read(&d.bed);
        let mut soil = d.soil_params();
        soil.snow_press.packs_pa = 150e3;
        d.set_soil_params(soil);
        assert_ne!(initial[1], read(&d.bed)[1]);
        d.bed.track(c);
        assert!(read(&d.bed)[0] < initial[0]);
    }

    #[test]
    fn tracks_survive_the_return_to_full_ground_without_moving_stocks() {
        for snow_depth in [0., 0.3] {
            let mut w = Domain::new_empty(move |_: [f64; 2]| Column {
                soil: [0., 0., 0.6, 0.],
                snow_depth,
                steepest: 0.,
                ..Default::default()
            });
            if snow_depth > 0. {
                use crate::sky::{Planet, Site, Sky, Spell};
                w.set_sky(
                    Sky::new(Planet::earth(), Site::default(), 0., Spell::fair(0., -7.)),
                    1.,
                );
            }
            let b = &mut w.bed;
            let p = Location::at_cell(-1602, 3202);
            let contact = wheel(p.relative_to(b.origin));
            let before = b.map.full(p.cell);
            let count = b.map.patches.len();
            let [x, _, z] = contact.point;
            let (s, bed, loaded, work) = b.coarse(x, z, contact.pressure, contact.width);
            assert_eq!(s, b.sample(x, z));
            assert_eq!(bed, b.bed(x, z, contact.width));
            assert_eq!(loaded, b.loaded(x, z, contact.pressure, contact.width));
            assert_eq!(work, b.loading(x, z, contact.pressure, contact.width));
            assert_eq!(bed.is_none(), snow_depth > 0.);
            assert_eq!(loaded < s.height, snow_depth > 0.);
            b.track(contact);
            let after = b.map.full(p.cell);
            assert!(after.env.water.bed < before.env.water.bed);
            if snow_depth > 0. {
                assert!(after.env.snow_pressed_m > 0.);
                assert_eq!(after.layer, before.layer);
            } else {
                assert!(after.layer.rut > 0. && after.layer.passes > 0.);
                assert!(
                    b.coarse(x, z, contact.pressure, contact.width)
                        .1
                        .unwrap()
                        .rut
                        > 0.
                );
            }
            assert_eq!(b.trace.ground_impulse_ns, contact.impulse);
            assert_eq!(b.map.patches.len(), count);
            assert!(b.map.leaves.is_empty());
            assert!(b.map.imprints.is_empty());
            assert_eq!(b.map.full(p.cell.map(|k| k + 4)), before);
            b.map.ensure(tile(p.cell), 0);
            assert_eq!(b.map.full(p.cell), after);
            assert_eq!(after.layer.soil, before.layer.soil);
            assert_eq!(after.env.snow_swe, before.env.snow_swe);
            let inventory = w.inventory();
            assert_eq!(inventory.minerals_m3, [0.; 4]);
            assert_eq!(inventory.water_equivalent_m3(), 0.);
        }
    }

    #[cfg(feature = "store")]
    #[test]
    fn distant_tracks_reopen_on_the_same_stored_ground() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("tracks");
        let make = || {
            Domain::new_empty(|_: [f64; 2]| Column {
                soil: [0., 0., 0.6, 0.],
                steepest: 0.,
                ..Default::default()
            })
        };
        let p = Location::at_cell(-1602, 3202);
        let mut last = 0.;
        for round in 1..=2 {
            let mut d = make();
            d.open_store(&path, 77, 42, 1)?;
            d.bed.track(wheel(p.relative_to(d.bed.origin)));
            d.flush_store()?;
            let after = d.bed.map.full(p.cell).layer.passes;
            eprintln!("store round {round}, passes {last} -> {after}");
            assert!(
                after > last,
                "store round {round}, passes {last} -> {after}"
            );
            let mut resumed = make();
            resumed.restore(&d.checkpoint()?)?;
            assert_eq!(resumed.bed.map.full(p.cell).layer.passes, after);
            last = after;
            d.close_store()?;
        }
        let mut d = make();
        d.open_store(&path, 77, 42, 1)?;
        d.bed.map.ensure(tile(p.cell), 0);
        d.flush_store()?;
        assert_eq!(d.bed.map.full(p.cell).layer.passes, last);
        d.close_store()
    }

    #[test]
    fn solver_cells_supply_the_slope_and_keep_their_pitch_under_a_load() {
        let mut w = Domain::new_empty(|[x, z]: [f64; 2]| Column {
            height: 0.1 * x - 0.05 * z,
            soil: [0., 0.6, 0., 0.],
            steepest: 0.2,
            ..Default::default()
        });
        let b = &mut w.bed;
        let p = Location::at_cell(-1591, 3209);
        let at = p.relative_to(b.origin);
        let i = b.map.ensure(tile(p.cell), 3);
        let count = b.map.patches.len();
        let c = wheel(at);
        let (s, bed, _, _) = b.coarse(at[0], at[2], c.pressure, c.width);
        assert!(bed.is_some());
        assert!((s.normal[0] / s.normal[1] + 0.1).abs() < 1e-12);
        assert!((s.normal[2] / s.normal[1] - 0.05).abs() < 1e-12);
        b.track(c);
        let t = &b.map.patches[i];
        assert_eq!(t.level, 3);
        assert!(t.data[t.index(p.cell)].layer.rut > 0.);
        assert!(!t.soil_active && !t.snow_active);
        assert_eq!(count, b.map.patches.len());
        b.map.ensure(tile(p.cell), 0);
        assert!(b.map.full(p.cell).layer.rut > 0.);
    }
}
