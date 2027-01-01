//! As for a wake, prepare each wheel against the same ground and
//! commit in contact order. Only the raster depends on a read ahead of
//! time. Ruts, shoulders and thrown grains always use the current bed.
use super::{Bearing, Contact, Coupling, Location, Rolling, Split, Tread, add};
use oxel_vehicle::Vehicle;

#[derive(Default)]
pub(super) struct Batch {
    pub collect: bool,
    loads: Vec<(Contact, Rolling, bool)>,
    prints: Vec<Print>,
}

pub(super) struct Print {
    pub grid: Split,
    pub cells: Vec<Bearing>,
    reached: Vec<Bearing>,
}

impl Batch {
    pub fn add(&mut self, c: Contact, w: Rolling, tread: bool) {
        self.loads.push((c, w, tread));
    }
}

impl Coupling {
    pub(super) fn collect_contacts(
        &mut self,
        vehicle: &mut Vehicle,
        send: impl FnOnce(&mut Vehicle, &mut Self),
    ) {
        // Never carry a partial batch into another contact if delivery
        // unwinds. While applying the batch, new loads act immediately.
        struct Delivery<'a>(&'a mut Coupling);
        impl Drop for Delivery<'_> {
            fn drop(&mut self) {
                self.0.dry.collect = false;
                self.0.dry.loads.clear();
            }
        }
        let delivery = Delivery(self);
        delivery.0.dry.collect = true;
        send(vehicle, delivery.0);
        delivery.0.press_together(vehicle);
    }

    fn press_together(&mut self, vehicle: &Vehicle) {
        let mut batch = std::mem::take(&mut self.dry);
        let loads = &batch.loads;
        let tread = |c: &Contact, has: bool| {
            has.then(|| vehicle.tread(c.wheel.expect("a tyre has a wheel") - vehicle.first))
        };
        if loads.len() > 1 {
            if batch.prints.len() < loads.len() {
                batch.prints.resize_with(loads.len(), || Print {
                    grid: Split(0),
                    cells: Vec::new(),
                    reached: Vec::new(),
                });
            }
            let draw_one = |i: usize, print: &mut Print| {
                let (c, wheel, has) = &loads[i];
                let centre = self.origin.translated(c.point);
                print.grid = self.pitch_for(c, centre, Self::direction(c));
                draw(
                    c,
                    wheel,
                    tread(c, *has),
                    centre,
                    print.grid,
                    &mut print.reached,
                    &mut print.cells,
                );
            };
            if self.allow_nested_workers() {
                crate::workers::each(&mut batch.prints[..loads.len()], 1, draw_one);
            } else {
                for (i, print) in batch.prints[..loads.len()].iter_mut().enumerate() {
                    draw_one(i, print);
                }
            }
        }
        for (i, &(c, wheel, has)) in loads.iter().enumerate() {
            let print = (loads.len() > 1).then(|| &mut batch.prints[i]);
            self.press_print(c, wheel, tread(&c, has), print);
        }
        self.dry = batch;
    }
}

/// A moving tread integrates to one normal load, with first moment at the
/// contact centre. Quadrature is bilinearly distributed to four centres.
pub(super) fn draw(
    c: &Contact,
    wheel: &Rolling,
    tread: Option<&Tread>,
    centre: Location,
    grid: Split,
    reached: &mut Vec<Bearing>,
    footprint: &mut Vec<Bearing>,
) {
    const BINS: f64 = 12.;
    let [fx, fz] = Coupling::direction(c);
    let pitch = grid.pitch();
    // Only centres bracketing a bin of the rotated print can carry
    // pressure. Include both ends of every bilinear interval.
    let [x, z] = [fx.abs(), fz.abs()];
    let dx = 0.5 * (c.width * z + c.length * x);
    let dz = 0.5 * (c.width * x + c.length * z);
    let [first, last] = [-1., 1.].map(|sign| {
        grid.at(centre.translated([sign * dx - pitch / 2., 0., sign * dz - pitch / 2.]))
    });
    let [wide, high] = [0, 1].map(|k| last[k] - first[k] + 2);
    reached.clear();
    reached.resize((wide * high) as usize, Bearing::default());
    #[cfg(feature = "work")]
    oxel_vehicle::work::STENCIL.add(reached.len());
    // A sample of a wide footprint stands for several cells.
    let [across, along] = [c.width, c.length].map(|v| (v / BINS / pitch).ceil().max(1.));
    let part = 1. / (across * along);
    let step = [c.width, c.length].map(|v| v / BINS);
    wheel.footprint(c, pitch, tread, |a, b, share, area| {
        for n in 0..(across * along) as usize {
            let (i, j) = (n % across as usize, n / across as usize);
            let a = a + if across > 1. {
                ((i as f64 + 0.5) / across - 0.5) * step[0]
            } else {
                0.
            };
            let b = b + if along > 1. {
                ((j as f64 + 0.5) / along - 0.5) * step[1]
            } else {
                0.
            };
            let p = centre.translated([
                a * fz + b * fx - pitch / 2.,
                0.,
                b * fz - a * fx - pitch / 2.,
            ]);
            let k = grid.at(p);
            let inside = |axis: usize| {
                let sub = (k[axis] - (p.cell[axis] << grid.0)) as f64;
                (p.local[2 * axis] - sub * pitch) / pitch
            };
            let (x, z) = (inside(0), inside(1));
            for (dx, dz, u) in [
                (0, 0, (1. - x) * (1. - z)),
                (1, 0, x * (1. - z)),
                (0, 1, (1. - x) * z),
                (1, 1, x * z),
            ] {
                if u <= 0. {
                    continue;
                }
                let key = add(k, dx, dz);
                let v = &mut reached[(key[0] - first[0] + wide * (key[1] - first[1])) as usize];
                v.key = key;
                v.share += u * share * part;
                v.area += u * area * part;
            }
        }
    });
    footprint.clear();
    footprint.extend(reached.iter().filter(|v| v.area > 0. || v.share > 0.));
}

#[cfg(test)]
mod tests {
    use super::*;

    use oxel_systems::ground::Ground;
    use oxel_vehicle::Road;

    #[test]
    fn a_groove_and_a_lug_sweep_the_same_distance() {
        for hz in [30, 60, 144] {
            let mut world = crate::Domain::new_empty(crate::TestBed {
                material: crate::Material::Sand,
                depth: 0.6,
                ..Default::default()
            });
            let bed = &mut world.bed;
            bed.map.ensure([0, 0], 0);
            let c = Contact {
                wheel: Some(0),
                point: [0.7, 0., 0.7],
                normal: [0., 1., 0.],
                forward: [0., 0., 1.],
                width: 0.3,
                length: 0.2,
                hub_speed: 0.2,
                normal_load: 100.,
                target_sinkage: Some(0.),
                dt: 1. / hz as f64,
                ..Default::default()
            };
            let centre = bed.origin.translated(c.point);
            let grid = bed.pitch_for(&c, centre, Coupling::direction(&c));
            let keys = [grid.at(centre), add(grid.at(centre), 1, 0)];
            let mut print = Print {
                grid,
                cells: Vec::new(),
                reached: Vec::new(),
            };
            for step in 0..hz {
                print.cells.clear();
                for (i, key) in keys.into_iter().enumerate() {
                    print.cells.push(Bearing {
                        key,
                        share: if i == step % 2 { 1. } else { 0. },
                        area: grid.pitch().powi(2),
                        ..Default::default()
                    });
                }
                bed.press_print(c, Rolling::default(), None, Some(&mut print));
            }
            for key in keys {
                let spot = bed.spot(key).unwrap();
                let passes = bed.map.sheet(spot.sheet).data[spot.cell].layer.passes;
                assert!((passes - 1.).abs() < 1e-12, "{hz} Hz: {passes}");
            }
        }
    }

    #[test]
    fn dry_guest_hull_and_tyre_share_a_patch_in_order() {
        let run = |batch: bool| {
            let mut world = crate::Domain::new_empty(crate::TestBed {
                material: crate::Material::Mud,
                depth: 0.3,
                moisture: 0.6,
                ..Default::default()
            });
            let mut car = Vehicle {
                first: 4,
                ..Default::default()
            };
            let bed = &mut world.bed;
            bed.map.ensure([0, 0], 0);
            bed.guest = Some([0, 0]);
            let load = Contact {
                point: [0.7, 0., 0.7],
                normal: [0., 1., 0.],
                forward: [0., 0., 1.],
                impulse: [0., -20., 0.],
                width: 0.22,
                length: 0.2,
                normal_load: 4800.,
                dt: 1. / 240.,
                ..Default::default()
            };
            let send = |v: &mut Vehicle, road: &mut Coupling| {
                road.roll(
                    Contact {
                        wheel: Some(v.first),
                        ..load
                    },
                    Rolling::default(),
                    Some(v.tread(0)),
                );
                road.apply(load);
            };
            if batch {
                // An interrupted delivery must leave neither a mode flag
                // nor an extra load for the next vehicle to pick up.
                #[cfg(panic = "unwind")]
                {
                    let interrupted =
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            bed.contacts(&mut car, |v, road| {
                                send(v, road);
                                panic!("interrupted delivery");
                            });
                        }));
                    assert!(interrupted.is_err());
                    assert!(!bed.dry.collect && bed.dry.loads.is_empty());
                    assert_eq!(bed.trace.ground_impulse_ns, [0.; 3]);
                }
                bed.contacts(&mut car, send);
            } else {
                send(&mut car, bed);
            }
            assert_eq!(bed.trace.ground_impulse_ns, [0., -40., 0.]);
            assert!(!bed.dry.collect && bed.dry.loads.is_empty());
            world.checkpoint().unwrap()
        };
        assert!(run(true) == run(false));
    }

    #[test]
    fn dry_guest_rechecks_the_pitch_before_pressing() {
        let mut world = crate::Domain::new_empty(crate::TestBed::default());
        let bed = &mut world.bed;
        let contact = Contact {
            wheel: Some(4),
            width: 0.34,
            length: 0.26,
            normal_load: 4200.,
            forward: [0.6, 0., 0.8],
            normal: [0., 1., 0.],
            ..Default::default()
        };
        let wheel = Rolling::default();
        // An earlier tyre has cleared the loose cover. A print prepared
        // for the finer grid must not be used on the bare solver cells.
        let mut old = Print {
            grid: Split(1),
            cells: Vec::new(),
            reached: Vec::new(),
        };
        draw(
            &contact,
            &wheel,
            None,
            bed.origin,
            old.grid,
            &mut old.reached,
            &mut old.cells,
        );
        bed.stencil(&contact, &wheel, None);
        assert_eq!(bed.grid, Split(0));
        let expected = std::mem::take(&mut bed.footprint);
        assert_ne!(old.cells, expected);
        bed.set_print(&contact, &wheel, None, Some(&mut old));
        assert_eq!(bed.footprint, expected);
    }
}
