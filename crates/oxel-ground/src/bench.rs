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
    use crate::{Controls, atlas::distance};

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
