//! Snow that a machine or a foot throws, and what stays in the air.
use super::{FRESH, Snow, known, rest};
use crate::{Bench, hand::drive_with, tick, ticks};
use oxel_ground::{Domain, Location};
use oxel_vehicle::Cargo;

/// Throw a block of snow once from a place, as a blade or a lug does.
fn throw(world: &mut Domain, from: [f64; 3], velocity: [f64; 3], kg: f64, snow: Snow) {
    let block = Cargo {
        velocity,
        snow_kg: kg,
        snow_density: snow.density,
        snow_temperature: snow.celsius,
        snow_bond: snow.bond,
        snow_grain: 1e-3 * snow.grain,
        source_extent: [0.2, 0.2],
        source_area: 0.04,
        source_axle: [1., 0., 0.],
        source_tangent: [0., 0.6, 0.8],
        ..Cargo::default()
    };
    drive_with(world, Location::ZERO, |road, origin, _| {
        let [x, _, z] = Location::new(from[0], 0., from[2]).relative_to(origin);
        road.exchange(Cargo {
            point: [x, from[1], z],
            ..block
        });
    });
}

/// Share of thrown snow that still hangs in the air when all lumps are down.
fn powder(snow: Snow) -> f64 {
    let mut world = snow.field(3.);
    throw(&mut world, [0., 0.5, 0.], [0., 3., 3.], 1., snow);
    let haze = |world: &Domain| {
        let grams = |p: &oxel_ground::Particle| f64::from(p.radius).powi(3) * 4.18879 * 917.;
        world
            .particles()
            .iter()
            .filter(|p| p.haze)
            .map(grams)
            .sum::<f64>()
    };
    haze(&world)
}

/// A concrete mixer of 60 cm turned 100 l of natural snow of 200 to 350 kg/m³
/// for up to two hours, 23 times. Below -1 °C it stayed fine for as long as it
/// turned. As soon as it had warmed to -1 °C it clung together to balls of 1 to
/// 4 cm, with no water to be seen, and from 0 °C and wet to lumps of 10 to 25.
/// The thermometer was good to 0.1 °C. The reading is where the engine throws
/// half as much powder as at -10 °C.
///
/// So a wheel in snow above -1 °C throws lumps and no smoke.
pub fn powder_or_lumps(bench: &mut Bench) {
    let share = |celsius: f64| {
        powder(Snow {
            depth: 0.3,
            density: 250.,
            celsius,
            ..FRESH
        })
    };
    let cold = share(-10.);
    let turns = (0..60)
        .map(|k| -3. + 0.05 * f64::from(k))
        .find(|&t| share(t) < 0.5 * cold)
        .unwrap_or(f64::NAN);
    bench.near("half the powder is gone at", "C", turns, -1., 0.3);
    bench.within(
        "powder at -0.2 C over that at -10 C",
        "",
        share(-0.2) / cold,
        0. ..=0.1,
    );
}

/// A road blower with an impeller of 79 cm and one of 81 cm threw snow of 110 to
/// 430 kg/m³ up at 45°. The distance is that of the heap from the machine,
/// drawn through points that scatter by a quarter. The first machine lets lumps
/// go, and they flew two thirds as far as in a vacuum. The second one grinds
/// the snow to smoke, which the air stops.
///
/// The rig throws blocks of 4 kg and 20 by 20 cm. Nobody measured the lumps.
pub fn thrown_far(bench: &mut Bench) {
    for (speed, lumps) in [(10., 7.2), (15., 15.2), (20., 25.6)] {
        let snow = Snow {
            depth: 0.1,
            density: 300.,
            celsius: -5.,
            ..FRESH
        };
        let mut world = Domain::new_box(snow, [[-1.5, -1.5], [1.5, 45.]]);
        let up = speed * f64::sqrt(0.5);
        throw(&mut world, [0., 1., 0.], [0., up, up], 4., snow);
        // Mean landing place of the lumps by mass.
        let [mut mass, mut way] = [0.; 2];
        let mut flying: Vec<(u32, f64, f64)> = vec![];
        for _ in 0..ticks(5.) {
            let seen: Vec<_> = world
                .particles()
                .iter()
                .filter(|p| !p.haze && p.velocity != [0.; 3])
                .map(|p| {
                    let z = p.position.relative_to(Location::ZERO)[2];
                    (p.id, f64::from(p.radius).powi(3), z)
                })
                .collect();
            for (id, m, z) in flying {
                if !seen.iter().any(|s| s.0 == id) {
                    mass += m;
                    way += m * z;
                }
            }
            flying = seen;
            rest(&mut world, tick());
        }
        let what = format!("{speed} m/s at 45 degrees");
        bench.near(&what, "m", way / mass, lumps, lumps / 4.);
    }
}

/// Crystals of 0.1 to 5 mm that fell on Kiruna, photographed twice on their way
/// through a tube. Over all shapes they fell with 0.44 D^0.19 m/s, D in mm, and
/// the middle speeds of most shapes lie within 0.08 of 0.43. Only round graupel
/// was faster, with 1.07 D. The rig drops loose snow of 100 kg/m³ and reads the
/// powder, whose two sizes hang in one cloud, and the smallest flakes.
///
/// Powder is as light here as crystals with the air between their branches. Flakes are
/// snowballs, so they fall faster than crystals, which catch more air.
pub fn flakes_fall(bench: &mut Bench) {
    let snow = Snow {
        depth: 0.1,
        density: 100.,
        celsius: -10.,
        ..FRESH
    };
    let mut world = snow.field(4.);
    // Snow that only drops does not come apart.
    throw(&mut world, [0., 6., 0.], [0., 0., 8.], 0.05, snow);
    rest(&mut world, 1.);
    let falls = |size: f64, near: std::ops::Range<f64>| {
        let bits = world.particles().iter().filter(|p| {
            let mm = 1e3 * f64::from(p.drop_diameter.max(2. * p.solid_radius));
            near.contains(&(mm / size))
        });
        let speeds: Vec<f64> = bits.map(|p| -p.velocity[1]).collect();
        speeds.iter().sum::<f64>() / speeds.len() as f64
    };
    let balls = Some("flakes are balls here, and real crystals catch more air");
    for (size, near, gap) in [(0.16, 0.8..1.2, None), (2., 0.7..1.4, balls)] {
        let measured = 0.44 * f64::powf(size, 0.19);
        let what = format!("{size} mm falls");
        known(
            bench.near(&what, "m/s", falls(size, near), measured, 0.12),
            gap,
        );
    }
}
