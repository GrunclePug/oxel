//! Dust that wheels and wind raise, how it hangs in the air and what light it
//! takes. What a wheel raises is a law of the road and the speed, so those rigs
//! ask the law, as do those of sand in wind. The others let go of a cloud.
use crate::{Bench, Reading, Rig, tick, ticks};
use oxel_drift::law::Surface;
use oxel_ground::{Column, Domain, Geology, Location, ROAD_DUST, Wind, road_dust};
use std::f64::consts::PI;

pub const RIGS: &[Rig] = &[
    Rig::new(
        "dust/speed-on-dirt-roads",
        "Midwest Research Institute 1998, Emission Factor Documentation for AP-42 Section 13.2.2, tables 4-11 and 4-12, https://www.epa.gov/sites/default/files/2020-10/documents/ap-42_13.2.2_background_report_unpaved_roads.pdf",
        speed_on_roads,
    ),
    Rig::new(
        "dust/speed-and-weight",
        "Gillies, Etyemezian, Kuhns, Nikolic and Gillette 2005, Atmos. Environ. 39, 2341-2347, fig. 2 and 6, https://doi.org/10.1016/j.atmosenv.2004.05.064",
        speed_and_weight,
    ),
    Rig::new(
        "dust/off-the-road",
        "Goossens and Buck 2011, Nellis Dunes final report, chapter 3, fig. 6, https://files.clarkcountynv.gov/clarknv/Environmental%20Sustainability/Desert%20Conservation/Completed%20Projects/2005%20-%20DAQEM%20Nellis%20Dunes%20Dust%20Emission%20and%20Human%20Health%20Risks/2005-DAQEM-574A-P-FinalReport-2011.pdf",
        off_the_road,
    ),
    Rig::new(
        "dust/watered-road",
        "Midwest Research Institute 1998, Emission Factor Documentation for AP-42 Section 13.2.2, table 4-18, https://www.epa.gov/sites/default/files/2020-10/documents/ap-42_13.2.2_background_report_unpaved_roads.pdf",
        watered_road,
    ),
    Rig::new(
        "dust/puff-in-wind",
        "Smith and Hay 1961 in Slade 1968, Meteorology and Atomic Energy, TID-24190, table 4.22, https://digital.library.unt.edu/ark:/67531/metadc1031834/",
        puff_in_wind,
    ),
    Rig::new(
        "dust/dust-lands",
        "Zhang and others 2014 in Zhang and Shao 2014, Atmos. Chem. Phys. 14, 12429-12441, fig. 4b, https://doi.org/10.5194/acp-14-12429-2014",
        dust_lands,
    ),
    Rig::new(
        "dust/light-it-takes",
        "Chepil and Woodruff 1957 and Patterson and Gillette 1977 in Appl. Sci. 2020, 10, 7530, table 1, https://doi.org/10.3390/app10217530",
        light_it_takes,
    ),
    Rig::new(
        "dust/wind-that-moves-sand",
        "Chepil 1945 and Zingg 1953 in Kok, Parteli, Michaels and Karam 2012, Rep. Prog. Phys. 75, 106901, fig. 2.2, https://arxiv.org/abs/1201.4353, and Fecan, Marticorena and Bergametti 1999, Ann. Geophys. 17, 149-157, table 1, https://doi.org/10.1007/s00585-999-0149-7",
        wind_that_moves_sand,
    ),
    Rig::new(
        "dust/sand-in-wind",
        "Martin and Kok 2017, Sci. Adv. 3, e1602569, table 1, https://arxiv.org/abs/1609.09458",
        sand_in_wind,
    ),
];

/// Air in kg/m³ on a warm day.
const AIR: f64 = 1.2;
/// Clouds.
const CLOUDS: Option<&str> = Some("known gap");
/// Share of the dust below 30 µm that is below 10 µm (AP-42, table 13.2.2-2).
const BELOW_10: f64 = 0.31;

fn known(reading: &mut Reading, gap: Option<&'static str>) {
    if let Some(issue) = gap {
        reading.gap(issue);
    }
}

/// PM10 in g for each km at a speed in km/h under a weight in kg, on a road with
/// this much silt and water by mass.
fn raised(silt: f64, water: f64, kmh: f64, kg: f64) -> f64 {
    1e6 * BELOW_10 * road_dust(silt, water, kmh / 3.6, kg)
}

/// A car of 1.5 to 1.7 t on three dry dirt roads in Arizona with 4 to 11 % of
/// silt and 0.2 % of water. Towers 5 m beside the road caught 207 g of PM10 for
/// each km at 56 km/h, 355 at 72 and 479 at 89, nine runs each. Alike runs differ
/// up to 2.3 times. On each road the fast car raised 2.0 to 2.8 times as much as
/// the slow one.
///
/// Dust in the engine grows with the speed to the power of 1.13, between this and
/// what others measured.
fn speed_on_roads(bench: &mut Bench) {
    let car = |kmh| raised(0.075, 0.002, kmh, 1600.);
    for (kmh, measured) in [(56., 207.), (72., 355.), (89., 479.)] {
        let what = format!("PM10 at {kmh} km/h");
        let range = measured / 1.9..=measured * 1.9;
        bench.within(&what, "g/km", car(kmh), range);
    }
    let got = car(89.) / car(56.);
    known(bench.near("89 over 56 km/h", "", got, 2.3, 0.4), CLOUDS);
}

/// Nine vehicles from a small car to a truck of 18 t drove the same road with 4
/// to 7 % of silt and less than half a percent of water at 16 to 81 km/h. What
/// each raised grew in proportion to its speed, and in proportion to its weight:
/// 0.003 g of PM10 for each km, km/h and kg. Cars and vans of 1.5 to 3.1 t lie
/// between that and twice that.
fn speed_and_weight(bench: &mut Bench) {
    // The pickup of the engine weighs 1650 kg.
    for (kg, kmh) in [(1650., 16.), (1650., 40.), (1650., 72.), (18e3, 40.)] {
        let measured = 0.003 * kg * kmh;
        let what = format!("PM10 of {kg} kg at {kmh} km/h");
        let range = measured / 2. ..=measured * 2.;
        bench.within(&what, "g/km", raised(0.055, 0.004, kmh, kg), range);
    }
    let got = raised(0.055, 0.004, 72., 1650.) / raised(0.055, 0.004, 16., 1650.);
    bench.near("72 over 16 km/h", "", got, 4.5, 1.);
}

/// A quad, a buggy and a dirt bike off the road on 17 kinds of desert soil, 3684
/// runs. The dust grew faster and faster with the speed. Means over all soils,
/// read off the figure: 2.6, 2.4 and 3.2 times as much at 40 as at 20 km/h, and
/// for the quad 8.6 times as much at 50 as at 10.
fn off_the_road(bench: &mut Bench) {
    let quad = |kmh| raised(0.24, 0.005, kmh, 350.);
    bench.near("40 over 20 km/h", "", quad(40.) / quad(20.), 2.7, 0.6);
    bench.near("50 over 10 km/h", "", quad(50.) / quad(10.), 8.6, 2.5);
}

/// Scrapers of 49 t on a haul road in Michigan at 21 to 32 km/h, dry at 1.7 % of
/// water by mass and then watered. Twice as much water left a fifth of the dust,
/// and five times as much a twentieth. Alike runs differ by 1.5 times. Trucks
/// this heavy only tell how much of the dry road's dust is left.
fn watered_road(bench: &mut Bench) {
    let scraper = |water| raised(0.077, water, 27., 49e3);
    for (percent, left) in [(2.3, 0.75), (3.5, 0.22), (8.7, 0.043)] {
        let got = scraper(percent / 100.) / scraper(0.017);
        let what = format!("dust left at {percent} % of water");
        bench.within(&what, "", got, left / 1.5..=left * 1.5);
    }
}

/// Projected area of the grains of a cloud in m².
fn shade(p: &oxel_ground::Particle) -> f64 {
    2. * PI * f64::from(p.radius).powi(3) / f64::from(p.drop_diameter)
}

fn kilos(p: &oxel_ground::Particle) -> f64 {
    4. / 3. * PI * f64::from(p.radius).powi(3) * 2650.
}

/// A level floor of one mineral, in the order gravel, sand, dirt and mud, with
/// its pores filled to some share.
#[derive(Clone, Copy)]
struct Floor(usize, f64);

impl Geology for Floor {
    fn column(&self, _: [i128; 2]) -> Column {
        let mut soil = [0.; 4];
        soil[self.0] = 0.3;
        Column {
            soil,
            moisture: self.1,
            ..Column::default()
        }
    }
}

/// Wind over loose grains, by its friction speed in m/s.
fn wind(friction: f64, roughness: f64) -> Wind {
    Wind {
        speed: friction / 0.4 * (10. / roughness).ln_1p(),
        towards: 0.,
        roughness,
    }
}

/// Charges of spores catapulted 2 m up in a near-neutral wind of 4 to 10 m/s.
/// Their deviation across the wind was 4.2 m after 100 m, 8.9 after 200 and 13.8
/// after 300. The spread is that between the ten runs. This is what makes a cloud
/// fade. The rig follows one cloud out of its small box.
fn puff_in_wind(bench: &mut Bench) {
    let mut world = Domain::new_box(Floor(2, 0.1), [[-0.5; 2], [0.5; 2]]);
    let share = f64::ln_1p(10. / 0.01) / f64::ln_1p(2. / 0.01);
    world.set_wind(Wind {
        speed: 6.5 * share,
        towards: 0.,
        roughness: 0.01,
    });
    world.release_dust(Location::new(0., 2., 0.), 0.5, 6e-6, 0.3);
    let mut curve = vec![];
    for _ in 0..ticks(80.) {
        world.step_empty(tick(), Location::ZERO);
        let Some(p) = world.particles().first() else {
            break;
        };
        let [x, _, z] = p.position.relative_to(Location::ZERO);
        curve.push([x.hypot(z), f64::from(p.scatter)]);
        if x.hypot(z) > 300. {
            break;
        }
    }
    for (metres, measured, spread) in [(100., 4.2, 1.1), (200., 8.9, 2.4), (300., 13.8, 3.5)] {
        let at = curve.iter().find(|[way, _]| *way >= metres);
        let got = at.map_or(f64::NAN, |[_, sigma]| *sigma);
        let what = format!("deviation after {metres} m");
        bench.near(&what, "m", got, measured, spread);
    }
    bench.curve(
        "puff",
        ["m", "m"],
        curve.into_iter().step_by(ticks(0.5) as usize),
    );
}

/// Glass grains of 2200 kg/m³ over a floor of sand in a wind tunnel, with three
/// winds. The speed is what lands on a square metre over what a cubic metre holds
/// just above. From 40 µm up it is the speed of falling and the wind makes no
/// difference. Below 10 µm the wind stirs dust into the sand up to ten times as
/// fast as it falls. Read off the figure to 15 %, and neighbouring sizes scatter
/// by a third. The grains here are of 2650 kg/m³, so those that fall are held to
/// a fifth more.
///
/// A trail in wind lives as long as this lets it.
fn dust_lands(bench: &mut Bench) {
    const HEAVIER: f64 = 2650. / 2200.;
    for (microns, friction, measured, gap) in [
        (7.5, 0.14, 0.0067, None),
        (7.5, 0.32, 0.02, None),
        (7.5, 0.49, 0.026, None),
        (17.5, 0.14, 0.023, None),
        (17.5, 0.32, 0.028, None),
        (17.5, 0.49, 0.05, None),
        (40., 0.32, 0.125 * HEAVIER, None),
        (65., 0.32, 0.27 * HEAVIER, None),
        (92., 0.32, 0.55 * HEAVIER, None),
    ] {
        let mut world = Domain::new_box(Floor(1, 0.), [[-1., -1.], [1., 12.]]);
        world.set_wind(wind(friction, 1.4e-4));
        world.release_dust(Location::new(0., 0.3, 0.), 0.05, microns * 1e-6, 0.3);
        let [mut lost, mut held, mut before] = [0., 0., f64::NAN];
        for _ in 0..ticks(40. / 60.) {
            world.step_empty(tick(), Location::ZERO);
            let Some(p) = world.particles().first() else {
                break;
            };
            let [sigma, y, kg] = [f64::from(p.scatter), p.position.local[1], kilos(p)];
            if before.is_finite() {
                lost += before - kg;
                // What a square metre of ground has over it, for each metre up.
                held += kg * (2. / PI).sqrt() / sigma * (-0.5 * (y / sigma).powi(2)).exp() * tick();
            }
            before = kg;
        }
        let what = format!("{microns} um at {friction} m/s of friction");
        let range = measured / 1.5..=measured * 1.5;
        known(bench.within(&what, "m/s", lost / held, range), gap);
    }
}

/// How far people saw through blowing dust on the plains, and how much of it was
/// in the air. 0.1 g/m³ left 710 m close to its source in Kansas and 220 m in
/// Texas. By the usual rule that sight ends where one part in fifty of the light
/// gets through, a gram takes 0.055 to 0.18 m² of light. Both laws come from a
/// later paper that lists them.
///
/// The picture takes the bare area of the grains. They bend aside as much light
/// again, which it counts as light that passed.
fn light_it_takes(bench: &mut Bench) {
    let mut world = Domain::new_box(Floor(2, 0.1), [[-0.5; 2], [0.5; 2]]);
    // Nothing coarser than 30 µm travels as far as these storms did.
    for (diameter, share) in &ROAD_DUST[..2] {
        world.release_dust(Location::new(0., 5., 0.), 0.01 * share, *diameter, 0.3);
    }
    world.step_empty(tick(), Location::ZERO);
    let [area, kg] = world
        .particles()
        .iter()
        .fold([0.; 2], |[a, m], p| [a + shade(p), m + kilos(p)]);
    let got = area / (1000. * kg);
    bench.within("light a gram of dust takes", "m2/g", got, 0.055..=0.18);
}

/// Dry loose sand of 0.2 to 0.27 mm in two wind tunnels began to move at 0.225 to
/// 0.31 m/s of friction, some 7 to 10 m/s of wind at 10 m over a flat beach. One
/// percent of water in sand of 0.27 mm raised that 1.5 times.
fn wind_that_moves_sand(bench: &mut Bench) {
    let start = |percent: f64| Surface::sand(0.25e-3, percent, AIR).start;
    bench.near("dry sand moves at", "m/s", start(0.), 0.27, 0.05);
    bench.near("damp over dry", "", start(1.) / start(0.), 1.49, 0.2);
}

/// Sand of 0.4 to 0.53 mm on three beaches and dunes, caught in boxes on masts
/// for days. By their law it carried 24 to 27 g each second over a metre at 0.45
/// m/s of friction, with a scatter of a fifth. It thinned by a factor of e every
/// 5.5 to 11 cm up, whatever the wind.
fn sand_in_wind(bench: &mut Bench) {
    let sand = Surface::sand(0.47e-3, 0., AIR);
    let got = 1000. * sand.load(0.45, AIR);
    bench.near("sand carried", "g/m/s", got, 25., 6.);
    let height = sand.grain.hop(0.45);
    bench.within("mean height", "m", height, 0.05..=0.11);
}
