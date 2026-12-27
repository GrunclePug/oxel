//! A distant wheel presses one solver cell, never a raster of the tread.
//! No soil or snow leaves that cell. A near wheel can resolve the two
//! shoulders of a rut and the loose matter that flies over them.
use super::{CELL, Contact, Coupling, Load, Press, sound};
use crate::archive::Track;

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

    pub(super) fn leave_track(&mut self, c: Contact) {
        if !sound(&c) || c.width <= 0. || c.length <= 0. || !c.hub_speed.is_finite() {
            return;
        }
        let key = self.origin.translated(c.point).cell;
        let (cell, level) = match self.map.index(key) {
            Some((t, i)) if self.map.patches[t].active => {
                let t = &self.map.patches[t];
                (t.data[i], t.level.max(Track::LEVEL))
            }
            _ => (self.map.full(key), Track::LEVEL),
        };
        self.count_contact(&c, Some(cell.env.water.depth > 0.));
        let area = (CELL * (1 << level) as f64).powi(2);
        let covered = (c.width * c.length / area).min(1.);
        let passes = c.hub_speed.abs() * c.dt / c.length;
        let pressure = c.normal_load / (c.width * c.length);
        let time = self.map.now + self.elapsed;
        let mut change = Track {
            time,
            ..Default::default()
        };
        if cell.env.snow_depth > 0.004 {
            let load = Press {
                pascals: pressure,
                covered,
                width: c.width,
                passes,
                dt: c.dt,
            };
            let soil = &self.soil;
            change.snow = cell
                .env
                .snow_with(time, &soil.snow_age, &soil.snow_bonds)
                .press_with(load, &soil.snow_press, &soil.snow_bonds);
        } else if cell.asphalt <= 0.5 && cell.layer.depth() > 0. {
            // Resolve a patch of the bed at tyre pressure, then retain only
            // the change of the cell mean. Spoil settles inside this cell.
            let mut layer = cell.layer;
            let load = Load {
                pressure,
                width: c.width,
                length: c.length,
                exposure: passes * covered,
                target_sinkage: self.marks.target_sinkage(&layer, &c, pressure, &self.soil),
                dt: c.dt,
                ..Default::default()
            };
            let rut = layer.press_covered_with(load, area, 0., covered, &self.soil);
            change.passes = load.exposure;
            change.rut = rut.depth;
            change.packing = (layer.compaction - cell.layer.compaction).max(0.);
        }
        if change.passes > 0. || change.rut > 0. || change.snow > 0. {
            self.map.track(key, change);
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
            let (s, bed, loaded) = b.coarse(x, z, contact.pressure, contact.width);
            assert_eq!(s, b.sample(x, z));
            assert_eq!(bed, b.bed(x, z, contact.width));
            assert_eq!(loaded, b.loaded(x, z, contact.pressure, contact.width));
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
        let (s, bed, _) = b.coarse(at[0], at[2], c.pressure, c.width);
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
