//! Uniform proving beds for vehicle measurements. Every cell, including
//! those generated later as the truck travels, comes from one prepared
//! column, so a run measures a single material without scenery.
use crate::{Column, Domain, Geology, Location, Material};

/// One column repeated over the plane, raised by `grade` metres per metre
/// along +Z and by `step` metres for Z beyond `step_z`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TestBed {
    pub material: Material,
    /// Loose mineral or snow depth in metres over a rigid bed.
    pub depth: f64,
    /// Volumetric pore filling in [0,1]. Snow ignores it.
    pub moisture: f64,
    /// Snow density in kg/m³, used only for Material::Snow.
    pub snow_density: f64,
    /// How far its bonds have set, 0 for snow just poured and 1 after weeks.
    pub snow_bond: f64,
    pub grade: f64,
    pub step_z: f64,
    pub step: f64,
    /// Standing water depth in metres above the bed.
    pub water: f64,
}

impl Geology for TestBed {
    fn repeats(&self) -> bool {
        self.grade == 0. && self.step == 0.
    }
    fn column(&self, cell: [i128; 2]) -> Column {
        let z = (cell[1] as f64 + 0.5) * crate::CELL;
        let height = self.grade * z
            + if z > self.step_z && self.step != 0. {
                self.step
            } else {
                0.
            };
        let depth = self.depth.max(0.);
        let bare = Column {
            // Only cells touching a step need the four-neighbour slope
            // search. Everywhere else this plane has a known gradient.
            steepest: if self.step == 0. || (z - self.step_z).abs() > crate::CELL {
                self.grade.abs()
            } else {
                f64::INFINITY
            },
            height,
            moisture: 0.,
            hardness: 1.,
            joints: 0.,
            ..Default::default()
        };
        let kind = match self.material {
            Material::Asphalt => {
                return Column {
                    asphalt: 1.,
                    water_level: (self.water > 0.).then_some(height + self.water),
                    ..bare
                };
            }
            // Snow over frozen, compact dirt.
            Material::Snow => {
                return Column {
                    height: height - depth,
                    soil: [0., 0., 0.05, 0.],
                    compaction: 1.,
                    snow_depth: depth,
                    snow_density: self.snow_density,
                    snow_bond: self.snow_bond,
                    ..bare
                };
            }
            Material::Gravel => 0,
            Material::Sand => 1,
            Material::Dirt => 2,
            _ => 3,
        };
        let mut soil = [0.; 4];
        soil[kind] = depth;
        // Pores below standing water are full, as in the bundled maps. An
        // unsaturated bed under an unbounded lake infiltrates everywhere at
        // once and keeps every tile of it active.
        let full = self.water > 0. || self.moisture >= 1.;
        Column {
            soil,
            moisture: self.moisture,
            water_level: full.then_some(height + self.water.max(0.)),
            ..bare
        }
    }
    fn temperature(&self) -> f64 {
        if self.material == Material::Snow {
            -5.
        } else {
            15.
        }
    }
}

/// Dust below 30 µm in kg that a vehicle of `kg` raises on each metre of road, by
/// the share of silt, the kg of water per kg of soil and the speed in m/s.
#[doc(hidden)]
pub fn road_dust(silt: f64, water: f64, speed: f64, kg: f64) -> f64 {
    crate::debris::dust_kg_per_m(silt, water, speed, kg)
}
/// Diameters of its grains in m, and how much of each there is for every kg of
/// it. What is coarser than 30 µm comes on top.
#[doc(hidden)]
pub const ROAD_DUST: [(f64, f64); 3] = crate::debris::DUST;

impl Domain {
    /// Let go of a round cloud of dirt with grains of one diameter, at rest and
    /// `sigma` metres wide.
    #[doc(hidden)]
    pub fn release_dust(&mut self, at: Location, kg: f64, diameter: f64, sigma: f64) {
        self.bed.debris.puff(at, kg, diameter, sigma);
    }
    /// The pickup at rest on a uniform bed, facing +Z at the origin.
    /// Intended for measurement benches and tests.
    #[doc(hidden)]
    pub fn on_test_bed(bed: TestBed) -> Self {
        Self::new_with_pickup(bed)
    }
    /// Turn the body about its nose axis in place, lifting it clear of the bed.
    #[doc(hidden)]
    pub fn roll_over(&mut self, angle: f64, lift: f64) {
        use oxel_systems::math::{Z, compose, turn};
        self.truck.orientation = compose(turn(Z, angle), self.truck.orientation);
        self.truck.position[1] += lift;
        self.truck.sync_wheels();
        self.show_pickup();
    }
}

#[cfg(test)]
mod settling {
    use super::*;
    use crate::divide::Scenario;
    use crate::{
        Controls,
        atlas::{add, distance},
    };

    /// Bare rock with a 45 degree ramp up to a plateau ahead of the truck.
    /// A trace of gravel already in motion is the residue debris and thinning
    /// slopes leave on rock behind a vehicle.
    fn ramp_with_film(film: f64) -> (Domain, f64) {
        let mut d = Domain::on_test_bed(TestBed {
            material: Material::Gravel,
            step_z: f64::INFINITY,
            ..Default::default()
        });
        let o = d.bed.origin.cell;
        for z in 20..48_i128 {
            for x in -20..=20_i128 {
                let k = add(o, x, z);
                let (t, i) = d.bed.map.index(k).unwrap();
                let tile = &mut d.bed.map.patches[t];
                assert_eq!(tile.level, 0);
                let zm = (z as f64 + 0.5) * crate::CELL;
                let c = &mut tile.data[i];
                c.layer.bed = (zm - 3.).clamp(0., 2.);
                if (3.5..4.8).contains(&zm) && x.abs() <= 12 {
                    c.layer.soil = [film, 0., 0., 0.];
                    c.layer.velocity = [0., -0.2];
                    c.layer.moisture = 0.9;
                }
                c.sync();
                let filmed = c.layer.soil[0] > 0.;
                tile.touch(d.bed.map.serial);
                if filmed {
                    tile.disturb(i);
                }
            }
        }
        d.bed.map.replan = true;
        let total = gravel(&d);
        (d, total)
    }
    fn gravel(d: &Domain) -> f64 {
        d.bed
            .map
            .patches
            .iter()
            .filter(|t| t.active)
            .map(|t| t.data.iter().map(|c| c.layer.soil[0]).sum::<f64>() * t.area())
            .sum()
    }

    fn settle(film: f64) -> (Domain, f64) {
        let (mut d, total) = ramp_with_film(film);
        assert!(total > 0.);
        for _ in 0..900 {
            d.step(
                1. / 60.,
                Controls {
                    brake: true,
                    ..Default::default()
                },
            );
        }
        assert!(
            (gravel(&d) - total).abs() <= 1e-9 * total,
            "film {film} m: {} of {total} m³",
            gravel(&d)
        );
        let moving = d
            .bed
            .map
            .patches
            .iter()
            .filter(|t| t.active && t.soil_active)
            .count();
        assert_eq!(moving, 0, "film {film} m: tiles still sliding after 15 s");
        (d, total)
    }
    /// Volume and greatest depth of the gravel on the ramp above its toe.
    fn on_ramp(d: &Domain) -> (f64, f64) {
        d.bed
            .map
            .patches
            .iter()
            .filter(|t| t.active)
            .flat_map(|t| t.data.iter().map(|c| (t.area(), c.layer)))
            .filter(|(_, l)| (0.5..1.99).contains(&l.bed))
            .fold((0., 0.), |(v, h), (a, l)| {
                (v + l.soil[0] * a, h.max(l.soil[0]))
            })
    }
    #[test]
    fn a_dusting_lodges_in_the_rock_and_its_tiles_sleep() {
        for film in [1e-12, 1e-9, 2e-5] {
            let (d, total) = settle(film);
            let (volume, _) = on_ramp(&d);
            assert!(
                volume > 0.9 * total,
                "film {film} m: only {volume} of {total} m³ stayed"
            );
        }
    }
    #[test]
    fn a_layer_of_gravel_slides_off_and_leaves_a_dusting() {
        let (d, total) = settle(0.01);
        let (volume, depth) = on_ramp(&d);
        assert!(
            volume > 0. && volume < 0.03 * total,
            "{volume} of {total} m³ stayed on the ramp"
        );
        assert!(depth < 1.1e-4, "{depth} m stayed on the ramp");
    }

    /// Only the wall of a rut that a fading load still holds up may keep the
    /// solver busy behind a truck, and no longer than the load lasts.
    #[test]
    fn the_track_behind_a_truck_on_a_level_bed_sleeps() {
        for (material, moisture, wait) in [
            (Material::Sand, 0.03, 0),
            (Material::Dirt, 0.35, 0),
            (Material::Mud, 0.9, 900),
        ] {
            let bed = TestBed {
                material,
                depth: 0.4,
                moisture,
                step_z: f64::INFINITY,
                ..Default::default()
            };
            let mut d = Domain::on_test_bed(bed);
            for _ in 0..400 {
                d.step(
                    1. / 60.,
                    Controls {
                        throttle: 0.6,
                        ..Default::default()
                    },
                );
            }
            for _ in 0..wait {
                d.step(
                    1. / 60.,
                    Controls {
                        brake: true,
                        ..Default::default()
                    },
                );
            }
            let m = &d.bed.map;
            let far = |moving: bool| {
                m.patches
                    .iter()
                    .filter(|t| {
                        distance(t.key, m.driver) > 2
                            && if moving { t.soil_active } else { t.stamp > 0 }
                    })
                    .count()
            };
            assert!(
                far(false) > 0,
                "{material:?}: the truck left no track behind"
            );
            assert_eq!(
                far(true),
                0,
                "{material:?}: tiles that nothing touches any more still move"
            );
        }
    }

    /// Cumulative distance, dynamic tiles and tiles still planned far behind.
    fn long_drive(mut d: Domain, metres: f64) -> Vec<(f64, usize, usize)> {
        let mut out = Vec::new();
        let mut travelled = 0.;
        let mut last = d.pose().position;
        let mut slow = 0;
        let mut s = 0;
        while travelled < metres && s < 400 {
            for _ in 0..60 {
                d.step(
                    1. / 60.,
                    Controls {
                        throttle: 1.,
                        steer: if (s / 8) % 2 == 0 { 0.05 } else { -0.05 },
                        ..Default::default()
                    },
                );
            }
            s += 1;
            let here = d.pose().position;
            let step = here.relative_to(last);
            travelled += step[0].hypot(step[2]);
            last = here;
            slow = if d.pose().velocity[0].hypot(d.pose().velocity[2]) < 1. {
                slow + 1
            } else {
                0
            };
            if slow >= 3 {
                let yaw = d.truck.yaw();
                d.relocate(here.translated([12. * yaw.sin(), 0., 12. * yaw.cos()]), yaw);
                last = d.pose().position;
                slow = 0;
            }
            let m = &d.bed.map;
            let far = m
                .patches
                .iter()
                .filter(|t| t.active && t.soil_active && distance(t.key, m.driver) > 60)
                .count();
            out.push((travelled, d.bed.trace.dynamic_tiles, far));
        }
        out
    }
    fn levels_off(name: &str, trace: &[(f64, usize, usize)], metres: f64) {
        let window = |lo: f64, hi: f64| {
            trace
                .iter()
                .filter(|r| r.0 >= lo && r.0 < hi)
                .map(|r| r.1)
                .max()
                .unwrap_or(0)
        };
        let early = window(0.25 * metres, 0.5 * metres);
        let late = window(0.75 * metres, f64::INFINITY);
        let far = trace.iter().rev().take(10).map(|r| r.2).max().unwrap();
        eprintln!(
            "{name}: max dynamic tiles {early} over {:.0}-{:.0} m, {late} beyond {:.0} m; remote sliding tiles {far}",
            0.25 * metres,
            0.5 * metres,
            0.75 * metres
        );
        assert!(
            trace.last().unwrap().0 >= metres,
            "{name} only covered {:.0} m",
            trace.last().unwrap().0
        );
        assert!(
            late as f64 <= 1.5 * early as f64,
            "{name}: dynamic tiles grew from {early} to {late}"
        );
    }

    #[test]
    #[ignore = "2 km drive on the bundled Divide map; slow release run"]
    fn dynamic_tiles_level_off_over_a_long_drive_on_the_divide_map() {
        let trace = long_drive(crate::divide::open(Scenario::ProvingGround, 42), 2000.);
        levels_off("divide", &trace, 2000.);
    }
    #[test]
    #[ignore = "1 km drives on three uniform beds; slow release run"]
    fn dynamic_tiles_level_off_over_a_long_drive_on_uniform_beds() {
        for (material, moisture) in [
            (Material::Dirt, 0.35),
            (Material::Sand, 0.03),
            (Material::Gravel, 0.1),
        ] {
            let bed = TestBed {
                material,
                depth: 0.4,
                moisture,
                step_z: f64::INFINITY,
                ..Default::default()
            };
            let trace = long_drive(Domain::on_test_bed(bed), 1000.);
            levels_off(&format!("{material:?}"), &trace, 1000.);
        }
    }
}

#[cfg(test)]
mod traffic {
    use super::*;
    use oxel_vehicle::{Controls, Detail, Vehicle, fleet, traffic::Lot};
    use std::time::Instant;

    #[test]
    #[ignore = "time real ground separately from the uniform-column vehicle rig"]
    fn distant_on_the_map() {
        for material in [
            Material::Asphalt,
            Material::Gravel,
            Material::Mud,
            Material::Snow,
        ] {
            let mut d = Domain::new_empty(TestBed {
                material,
                depth: if material == Material::Snow {
                    0.12
                } else {
                    0.5
                },
                moisture: if material == Material::Mud { 0.7 } else { 0.05 },
                snow_density: 260.,
                ..Default::default()
            });
            let mut lot = Lot::default();
            let controls = Controls {
                throttle: 0.65,
                steer: 0.01,
                ..Default::default()
            };
            let builds = [fleet::pickup(), fleet::sedan(), fleet::sixwheeler()];
            let tiles = d.bed.map.patches.len();
            for i in 0..200 {
                let mut v =
                    Vehicle::new(builds[i % 3].clone()).put(300. + i as f64 * 5., 0., 0., &d.bed);
                v.first = i * 8;
                lot.add(v, controls, Detail::Far);
            }
            let dt = 1. / 60.;
            for _ in 0..60 {
                lot.step(dt, &mut d.bed);
            }
            let before = d.bed.trace.dry_contacts;
            let mut runs = [0.; 21];
            for time in &mut runs {
                let start = Instant::now();
                for _ in 0..10 {
                    assert_eq!(lot.step(dt, &mut d.bed), 200);
                }
                *time = start.elapsed().as_secs_f64() * 1e6 / 10.;
            }
            let contacts = d.bed.trace.dry_contacts - before;
            assert_eq!(contacts, 932 * 210, "{material:?}");
            let moving = (0..200).filter(|&i| lot.get(i).speed() > 0.1).count();
            runs.sort_by(f64::total_cmp);
            eprintln!(
                "{material:?}, {moving} moving, 200 far with map, median {:.1} us, p95 {:.1} us",
                runs[10], runs[19]
            );
            assert!((0..200).all(|i| lot.get(i).detail() == Detail::Far));
            assert_eq!(d.bed.map.patches.len(), tiles);
        }
    }
}
