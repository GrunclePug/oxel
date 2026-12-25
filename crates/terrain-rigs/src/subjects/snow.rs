//! Snow on the ground and what lifts it. The kinds of snow differ in density,
//! temperature, wetness, bonds and grains.
//!
//! Where a law alone is the subject, a rig asks one column of snow
//! ([`Sample`]). Where the snow around matters, it asks a small closed box.
use crate::{Reading, Rig, tick, ticks};
use terrain::{CELL, Column, Contact, Domain, Geology, Location};
use terrain_soil::native::snow::Press;

mod aged;
mod blown;
mod drifted;
mod heaped;
mod pressed;
mod thrown;

pub const RIGS: &[Rig] = &[
    Rig::new(
        "snow/pressure-density",
        "Abele and Gow 1975, CRREL Research Report 336, fig. 8c and 8d with the text on p. 15 and 16, https://apps.dtic.mil/sti/pdfs/ADA012113.pdf",
        pressed::pressure_density,
    ),
    Rig::new(
        "snow/ruts-of-trucks",
        "Richmond 1995, CRREL Report 95-7, table 1, https://coldregionsresearch.tpub.com/CR95_07/CR95_070009.htm",
        pressed::ruts_of_trucks,
    ),
    Rig::new(
        "snow/ruts-of-a-light-car",
        "Richmond, Blaisdell and Green 1990, CRREL Report 90-13, tables 2 and 6, https://apps.dtic.mil/sti/pdfs/ADA232866.pdf",
        pressed::ruts_of_a_light_car,
    ),
    Rig::new(
        "snow/old-snow-carries",
        "Abele 1967 in Abele 1990, CRREL Monograph 90-3, fig. 36, https://apps.dtic.mil/sti/pdfs/ADA231490.pdf",
        pressed::old_snow,
    ),
    Rig::new(
        "snow/packed-zone",
        "Wuori 1962 in Abele 1990, CRREL Monograph 90-3, fig. 40, 42 and 45, https://apps.dtic.mil/sti/pdfs/ADA231490.pdf",
        pressed::packed_zone,
    ),
    Rig::new(
        "snow/passes-of-a-roller",
        "Kragelskii 1945 in Abele 1990, CRREL Monograph 90-3, fig. 51, https://apps.dtic.mil/sti/pdfs/ADA231490.pdf",
        pressed::passes_of_a_roller,
    ),
    Rig::new(
        "snow/warmth-and-packing",
        "Kragelskii 1945 in Abele 1990, CRREL Monograph 90-3, fig. 53 and p. 35, https://apps.dtic.mil/sti/pdfs/ADA231490.pdf",
        pressed::warmth_and_packing,
    ),
    Rig::new(
        "snow/rolling-resistance",
        "Blaisdell, Richmond, Shoop, Green and Alger 1990, CRREL Report 90-9, table 1, https://apps.dtic.mil/sti/tr/pdf/ADA230102.pdf",
        pressed::rolling_resistance,
    ),
    Rig::new(
        "snow/pull-of-a-tyre",
        "Blaisdell, Richmond, Shoop, Green and Alger 1990, CRREL Report 90-9, table 1, https://apps.dtic.mil/sti/tr/pdf/ADA230102.pdf",
        pressed::pull_of_a_tyre,
    ),
    Rig::new(
        "snow/wind-that-lifts",
        "Li and Pomeroy 1997, J. Appl. Meteorol. 36, 205-213, abstract and eq. 3, https://doi.org/10.1175/1520-0450(1997)036<0205:EOTWSF>2.0.CO;2",
        blown::wind_that_lifts,
    ),
    Rig::new(
        "snow/kinds-of-snow-in-wind",
        "Clifton, Ruedi and Lehning 2006, J. Glaciol. 52, 585-596, tables 1 and 3, https://doi.org/10.3189/172756506781828430",
        blown::kinds_of_snow,
    ),
    Rig::new(
        "snow/drift-in-wind",
        "Takeuchi 1980, J. Glaciol. 26, 481-492, table II, https://doi.org/10.3189/S0022143000010996, and Kobayashi 1972, Contrib. Inst. Low Temp. Sci. A24, 1-58, eq. IV.1, https://eprints.lib.hokudai.ac.jp/repo/huscap/all/20236/A24_p1-58.pdf",
        blown::drift_in_wind,
    ),
    Rig::new(
        "snow/drift-is-low",
        "Nishimura, Sugiura, Nemoto and Maeno 1998, Ann. Glaciol. 26, 184-190, eq. 1 and table 2, https://doi.org/10.3189/1998AoG26-1-184-190",
        blown::drift_is_low,
    ),
    Rig::new(
        "snow/trench-in-wind",
        "Kobayashi 1972, Contrib. Inst. Low Temp. Sci. A24, 1-58, p. 41, https://eprints.lib.hokudai.ac.jp/repo/huscap/all/20236/A24_p1-58.pdf",
        drifted::trench_in_wind,
    ),
    Rig::new(
        "snow/ruts-in-wind",
        "Kobayashi 1972, Contrib. Inst. Low Temp. Sci. A24, 1-58, p. 29 to 31 and fig. 20, https://eprints.lib.hokudai.ac.jp/repo/huscap/all/20236/A24_p1-58.pdf",
        drifted::ruts_in_wind,
    ),
    Rig::new(
        "snow/drift-comes-back",
        "Kobayashi 1972, Contrib. Inst. Low Temp. Sci. A24, 1-58, section V, https://eprints.lib.hokudai.ac.jp/repo/huscap/all/20236/A24_p1-58.pdf",
        drifted::drift_comes_back,
    ),
    Rig::new(
        "snow/wind-behind-a-fence",
        "Peña, Bechmann, Conti and Angelou 2016, Wind Energ. Sci. 1, 101-114, fig. 9, case I, https://doi.org/10.5194/wes-1-101-2016",
        drifted::wind_behind_a_fence,
    ),
    Rig::new(
        "snow/calm-behind-a-block",
        "Hosker 1981, NOAA Tech. Memo. ERL ARL-108, eq. 2-8a and 2-8c, https://www.osti.gov/servlets/purl/5359876",
        drifted::calm_behind_a_block,
    ),
    Rig::new(
        "snow/drifts-at-a-fence",
        "Tabler 2003, Controlling Blowing and Drifting Snow with Snow Fences and Road Design, tables 3.4 and 3.5, https://www.esf.edu/willow/documents/Tabler2003-ControllingBlowingandDriftingSnow.pdf, and Tabler 1980, J. Glaciol. 26, 405-419, table II",
        drifted::drifts_at_a_fence,
    ),
    Rig::new(
        "snow/powder-or-lumps",
        "Steinkogler, Gaume, Loewe, Sovilla and Lehning 2015, J. Geophys. Res. Earth Surf. 120, 1107-1126, fig. 8, https://doi.org/10.1002/2014JF003294",
        thrown::powder_or_lumps,
    ),
    Rig::new(
        "snow/thrown-far",
        "Shimoda and Sato 1969, Seppyo 31, 85-94, fig. 11, https://www.jstage.jst.go.jp/article/seppyo1941/31/4/31_4_85/_pdf",
        thrown::thrown_far,
    ),
    Rig::new(
        "snow/flakes-fall",
        "Vazquez-Martin, Kuhn and Eliasson 2021, Atmos. Chem. Phys. 21, 7545-7565, table 3, https://doi.org/10.5194/acp-21-7545-2021",
        thrown::flakes_fall,
    ),
    Rig::new(
        "snow/heap-of-old-snow",
        "Willibald, Loewe, Theile, Dual and Schneebeli 2020, J. Glaciol. 66, 658-666, fig. 4, https://doi.org/10.1017/jog.2020.36",
        heaped::heap_of_old_snow,
    ),
    Rig::new(
        "snow/heap-of-broken-snow",
        "Kuroiwa, Mizuno and Takeuchi 1967 in Willibald and others 2020, J. Glaciol. 66, 658-666, fig. 4, https://doi.org/10.1017/jog.2020.36",
        heaped::heap_of_broken_snow,
    ),
    Rig::new(
        "snow/chute",
        "Bouchet, Naaim, Bellot and Ousset 2004, Ann. Glaciol. 38, 30-34, table 1, https://doi.org/10.3189/172756404781815130",
        heaped::chute,
    ),
    Rig::new(
        "snow/sieved-snow-bonds",
        "Van Herwijnen and Miller 2013, J. Glaciol. 59, 269-274, table 1, https://doi.org/10.3189/2013JoG12J094",
        aged::sieved_snow_bonds,
    ),
    Rig::new(
        "snow/pressed-snow-sets",
        "Ramseier and Sander 1966, CRREL Research Report 189, table I, https://erdc-library.erdc.dren.mil/jspui/bitstream/11681/22901/1/Research%20Report%20189.pdf",
        aged::pressed_snow_sets,
    ),
    Rig::new(
        "snow/pressed-snow-hardens",
        "Jellinek 1959, J. Glaciol. 3, 345-354, table II, https://doi.org/10.3189/S0022143000017019",
        aged::pressed_snow_hardens,
    ),
    Rig::new(
        "snow/track-sets",
        "Kragelskii and Shakhov 1945 in Abele 1990, CRREL Monograph 90-3, fig. 52, https://apps.dtic.mil/sti/pdfs/ADA231490.pdf",
        aged::track_sets,
    ),
    Rig::new(
        "snow/new-snow-settles",
        "Schleef and Loewe 2013, J. Glaciol. 59, 233-243, fig. 6, https://doi.org/10.3189/2013JoG12J076",
        aged::new_snow_settles,
    ),
    Rig::new(
        "snow/new-snow-is-light",
        "Helfricht, Hartl, Koch, Marty and Olefs 2018, Hydrol. Earth Syst. Sci. 22, 2655-2668, abstract and eq. 4 and 5, https://doi.org/10.5194/hess-22-2655-2018",
        aged::new_snow_is_light,
    ),
    Rig::new(
        "snow/wet-snow-holds",
        "Coleou and Lesaffre 1998, Ann. Glaciol. 26, 64-68, table 1, https://doi.org/10.3189/1998AoG26-1-64-68",
        aged::wet_snow_holds,
    ),
    Rig::new(
        "snow/snow-melts",
        "Ismail, Bogacki, Disse, Schaefer and Kirschbauer 2023, The Cryosphere 17, 211-231, fig. 11, https://doi.org/10.5194/tc-17-211-2023",
        aged::snow_melts,
    ),
];

/// Snow as a material, tyres on fresh snow, and clouds.
const MATERIAL: Option<&str> = Some("known gap");
const TYRES: Option<&str> = Some("known gap");
const CLOUDS: Option<&str> = Some("known gap");
/// Its rut comes out deeper with cells of 70 mm than with those of 0.14 m.
const CELLS: Option<&str> = Some("known gap");

/// Note a gap that some rows of a table have and others do not.
fn known(reading: &mut Reading, gap: Option<&'static str>) {
    if let Some(issue) = gap {
        reading.gap(issue);
    }
}

/// One kind of snow, level on frozen dirt.
#[derive(Clone, Copy)]
struct Snow {
    /// Metres.
    depth: f64,
    /// kg/m³.
    density: f64,
    celsius: f64,
    /// Bonds as a share of those that weeks of rest give.
    bond: f64,
    /// Width of the grains in mm.
    grain: f64,
}

/// Fresh snow without bonds, such as falls or comes out of a sieve.
const FRESH: Snow = Snow {
    depth: 0.1,
    density: 100.,
    celsius: -10.,
    bond: 0.,
    grain: 0.3,
};
/// Rounded grains of 0.7 to 1.4 mm.
const OLD_GRAINS: f64 = 1.2;

impl Geology for Snow {
    fn column(&self, _: [i128; 2]) -> Column {
        Column {
            height: -self.depth,
            soil: [0., 0., 0.05, 0.],
            compaction: 1.,
            moisture: 0.,
            hardness: 1.,
            joints: 0.,
            snow_depth: self.depth,
            snow_density: self.density,
            snow_bond: self.bond,
            snow_grain_mm: self.grain,
            ..Column::default()
        }
    }
    fn temperature(&self) -> f64 {
        self.celsius
    }
}

impl Snow {
    /// A square field between walls this many metres from its middle.
    fn field(self, half: f64) -> Domain {
        Domain::new_box(self, [[-half; 2], [half; 2]])
    }
    /// One column cut out of it.
    fn sample(self) -> Sample {
        Sample {
            column: terrain_hydro::Column {
                snow_depth: self.depth,
                snow_swe: 1e-3 * self.depth * self.density,
                snow_temp_c: self.celsius,
                snow_bond: self.bond,
                snow_grain_m: 1e-3 * self.grain,
                ..Default::default()
            },
            seconds: 0.,
        }
    }
}

/// Snow in a cylinder or a box, without a world around it.
#[derive(Clone, Copy)]
struct Sample {
    column: terrain_hydro::Column,
    /// Time since it was put there.
    seconds: f64,
}

impl Sample {
    /// kg/m³ without what is liquid.
    fn density(&self) -> f64 {
        1e3 * self.column.snow_swe / self.column.snow_depth
    }
    /// As it is now.
    fn snow(&self) -> terrain_soil::native::snow::Snow {
        self.column.snow(self.seconds)
    }
    /// Press with a piston for a time, take the load off and wait a second.
    fn press(&mut self, pascals: f64, seconds: f64) {
        self.load(pascals, 0., seconds);
    }
    /// Roll over it once with a wide roller.
    fn roll(&mut self, pascals: f64) {
        self.load(pascals, 1., 0.2);
    }
    fn load(&mut self, pascals: f64, passes: f64, seconds: f64) {
        let ticks = ticks(seconds);
        let part = Press {
            pascals,
            covered: 1.,
            width: 0.,
            passes: passes / f64::from(ticks),
            dt: tick(),
        };
        for _ in 0..ticks {
            self.seconds += tick();
            self.column.press_snow(part, self.seconds);
        }
        self.seconds += 1.;
    }
}

/// A flat load of some length and width in m, both along Z and X.
#[derive(Clone, Copy)]
struct Plate {
    length: f64,
    width: f64,
    pascals: f64,
}

impl Plate {
    /// Push down for one tick with the middle at a place.
    fn push(self, world: &mut Domain, at: [f64; 2], speed: f64) {
        let place = Location::new(at[0], 0., at[1]);
        world.step_with(tick(), place, |ground, origin, dt| {
            let [x, _, z] = place.relative_to(origin);
            let load = self.pascals * self.length * self.width;
            ground.apply(Contact {
                point: [x, ground.height(x, z), z],
                normal: [0., 1., 0.],
                forward: [0., 0., 1.],
                impulse: [0., -load * dt, 0.],
                normal_load: load,
                pressure: self.pascals,
                length: self.length,
                width: self.width,
                hub_speed: speed,
                dt,
                ..Contact::default()
            });
        });
    }
    /// Stand at the origin for a time in s.
    fn stand(self, world: &mut Domain, seconds: f64) {
        for _ in 0..ticks(seconds) {
            self.push(world, [0.; 2], 0.);
        }
    }
    /// Roll over the origin along Z at a speed in m/s, then leave it for a second.
    fn roll(self, world: &mut Domain, speed: f64) {
        let way = self.length + 0.6;
        for k in 0..ticks(2. * way / speed) {
            self.push(world, [0., speed * tick() * f64::from(k) - way], speed);
        }
        rest(world, 1.);
    }
}

fn rest(world: &mut Domain, seconds: f64) {
    for _ in 0..ticks(seconds) {
        world.step_empty(tick(), Location::ZERO);
    }
}

/// Volume in m³ missing from a level field up to its walls.
fn taken(world: &Domain, half: f64) -> f64 {
    let n = (half / CELL).round() as i128;
    let cells = (-n..n).flat_map(|x| (-n..n).map(move |z| [x, z]));
    let drop = |[x, z]: [i128; 2]| -world.sample(middle_of(x, z)).height;
    cells.map(drop).sum::<f64>() * CELL * CELL
}

/// The middle of a cell, where a sample is that cell alone.
fn middle_of(x: i128, z: i128) -> Location {
    let [x, z] = [x, z].map(|k| (k as f64 + 0.5) * CELL);
    Location::new(x, 0., z)
}
