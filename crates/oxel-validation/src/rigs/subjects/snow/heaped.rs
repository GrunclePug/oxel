//! Snow that slides and comes to rest.
use super::{FRESH, OLD_GRAINS, Snow, known, middle_of, rest};
use crate::{Bench, hand::drive_with, tick, ticks};
use oxel_ground::{Brush, CELL, Column, Domain, Geology, Location, Material, Tool};
use oxel_vehicle::Cargo;

/// Pour snow slowly on the middle of a floor and read how steep the heap is, in
/// degrees. It is the slope of a line through all cells between a fifth and four
/// fifths of its height.
fn heap(snow: Snow) -> f64 {
    const HALF: i128 = 14;
    /// Metres a second in the middle, and how far from there the last bits land.
    const SIEVE: [f64; 2] = [0.4, 0.27];
    let mut world = Snow { depth: 0., ..snow }.field(HALF as f64 * CELL);
    let middle = (-2..2).flat_map(|x| (-2..2).map(move |z| middle_of(x, z)));
    let falls: Vec<_> = middle
        .filter_map(|at| {
            let [x, _, z] = at.relative_to(Location::ZERO);
            let share = 1. - (x * x + z * z) / SIEVE[1].powi(2);
            (share > 0.).then_some((at, share * SIEVE[0] * tick() * CELL * CELL))
        })
        .collect();
    for _ in 0..ticks(15.) {
        drive_with(&mut world, Location::ZERO, |ground, origin, _| {
            for &(at, m3) in &falls {
                let [x, _, z] = at.relative_to(origin);
                ground.exchange(Cargo {
                    contact: true,
                    point: [x, ground.height(x, z), z],
                    snow_kg: m3 * snow.density,
                    snow_density: snow.density,
                    snow_temperature: snow.celsius,
                    snow_grain: 1e-3 * snow.grain,
                    ..Cargo::default()
                });
            }
        });
    }
    rest(&mut world, 2.);
    let cells = (-HALF..HALF).flat_map(|x| (-HALF..HALF).map(move |z| [x, z]));
    let flank: Vec<[f64; 2]> = cells
        .map(|[x, z]| {
            let away = (x as f64 + 0.5).hypot(z as f64 + 0.5) * CELL;
            [away, world.sample(middle_of(x, z)).height]
        })
        .collect();
    let top = flank.iter().map(|[_, y]| *y).fold(0., f64::max);
    let flank: Vec<_> = flank
        .into_iter()
        .filter(|[_, y]| (0.2..0.8).contains(&(y / top)))
        .collect();
    let mean = |k: usize| flank.iter().map(|c| c[k]).sum::<f64>() / flank.len() as f64;
    let [r0, y0] = [mean(0), mean(1)];
    let sum = |f: &dyn Fn(&[f64; 2]) -> f64| flank.iter().map(f).sum::<f64>();
    let slope = sum(&|[r, y]| (r - r0) * (y - y0)) / sum(&|[r, _]| (r - r0).powi(2));
    (-slope).atan().to_degrees()
}

/// Rounded grains of machine-made snow, 0.7 to 1.4 mm, sieved on a small plate
/// from just above the heap. The angles in the law are fitted to this. The heap here
/// is 2 m wide and comes to rest some degrees flatter than the slope that gives way.
pub fn heap_of_old_snow(bench: &mut Bench) {
    for (celsius, measured, spread) in [
        (-22., 30., 3.),
        (-15., 32., 3.),
        (-5., 36., 3.),
        (-2., 41., 3.),
    ] {
        let what = format!("rounded grains at {celsius} C");
        let got = heap(Snow {
            density: 400.,
            grain: OLD_GRAINS,
            celsius,
            ..FRESH
        });
        bench.near(&what, "degrees", got, measured, spread).fitted();
    }
}

/// Snow broken to bits, as a plough or a wheel does it, stands steeper than old
/// round grains. Points of Kuroiwa and others 1967, read off the figure of
/// Willibald and others. New snow from a sieve stood at 62° at -12 °C (Eidevåg
/// and others 2022, fig. 9). The heap of old grains falls from higher there and
/// is flatter, so the way snow is poured matters as much as its kind.
pub fn heap_of_broken_snow(bench: &mut Bench) {
    for (celsius, measured) in [(-20., 45.), (-12., 47.), (-3.5, 55.)] {
        let what = format!("broken snow at {celsius} C");
        let got = heap(Snow {
            density: 150.,
            celsius,
            ..FRESH
        });
        known(
            bench.near(&what, "degrees", got, measured, 3.),
            (celsius == -20.).then_some(
                "the coldest heap stands 0.7 degrees too steep, for a cause not found yet",
            ),
        );
    }
}

/// A plane that falls along Z.
struct Chute(f64, f64);

impl Geology for Chute {
    fn column(&self, [_, z]: [i128; 2]) -> Column {
        Column {
            height: -self.0 * (z as f64 + 0.5) * CELL,
            hardness: 1.,
            joints: 0.,
            moisture: 0.,
            ..Column::default()
        }
    }
    fn temperature(&self) -> f64 {
        self.1
    }
}

/// Small rounded grains of 220 to 360 kg/m³ fed down a channel of 10 m by 20 cm
/// with a rough floor, at -20 to -25 °C. Six metres down the flow was 6 to 9 cm
/// thick and steady for half a minute. Its speed is that at the floor plus half
/// of what the shear adds, the mean of the runs at one slope. Runs at one slope
/// lay 0.7 m/s apart.
///
/// Here the snow is poured in at the top as fast as it left there, and the speed
/// is what passes over how thick it is.
pub fn chute(bench: &mut Bench) {
    // Slope in degrees, thickness in m, speed in m/s.
    for (degrees, thick, measured) in [(31., 0.079, 3.5), (35., 0.079, 4.4), (39., 0.071, 5.4)] {
        let slope = f64::tan(f64::to_radians(degrees));
        let mut world = Domain::new_box(Chute(slope, -20.), [[-3. * CELL, -0.5], [3. * CELL, 9.]]);
        // Metres along the plane become metres on the map.
        let along = f64::to_radians(degrees).cos();
        let feed = Brush {
            tool: Tool::PourSoil,
            material: Material::Snow,
            radius: 0.25,
            strength: 1.,
            moisture: 0.,
        };
        // The brush is round, so find what it adds in one second at strength one.
        let added = |world: &Domain| world.inventory().snow_swe_m3;
        let before = added(&world);
        world.brush(Location::ZERO, feed, 1.);
        let per_s = (added(&world) - before) / 0.15;
        let wanted = thick * measured * (6. * CELL);
        let feed = Brush {
            strength: wanted / per_s,
            ..feed
        };
        let [steps, counted] = [6., 2.].map(ticks);
        let mut thickness = 0.;
        for k in 0..steps {
            world.brush(Location::ZERO, feed, tick());
            world.step_empty(tick(), Location::ZERO);
            if k >= steps - counted {
                let z = (6. * along / CELL) as i128;
                let row = (-3..3).map(|x| world.sample(middle_of(x, z)).snow);
                // Thickness is measured upright here and across the flow there.
                thickness += row.sum::<f64>() / 6. * along / f64::from(counted);
            }
        }
        let got = wanted / (6. * CELL) / thickness;
        let what = format!("speed at {degrees} degrees");
        bench.near(&what, "m/s", got, measured, 0.7);
    }
}
