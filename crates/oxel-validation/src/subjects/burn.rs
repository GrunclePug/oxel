//! Rocket and piston engines and what their exhaust does, against published
//! measurements. `crates/oxel-burn/data` holds the targets (`expected.json`),
//! measured data and sources (`SOURCES.md`).
use crate::{Bench, Rig, Targets, tick, ticks};
use oxel_burn::{
    blast::*, cool::*, engine::*, flame::CELLS, gas::*, gears::*, makes::*, nozzle::*, piston::*,
    plume::*, scour::*, system::*, table::*, tank::*,
};
use oxel_ground::{Blown, CELL, Column, Domain, Geology, Inventory};
use oxel_systems::ground::{Ground, Surface};
use oxel_systems::{Air, Body, Graph, Location, Look, Port, Ports, Slot, Time};
use oxel_vehicle::{
    Controls, Road, TyreKind, Vehicle,
    rigid::{RADIUS, SPIN_INERTIA},
};
use std::{
    f64::consts::PI,
    sync::{Arc, LazyLock},
};

pub const RIGS: &[Rig] = &[
    Rig::new(
        "burn/equilibrium",
        "NASA CEA 3.3.4, 250 drawn points, https://github.com/nasa/cea",
        equilibrium,
    ),
    Rig::new(
        "burn/thrust",
        "Data sheets and flight reports of nine engines, tags in crates/oxel-burn/data/SOURCES.md",
        thrust,
    ),
    Rig::new(
        "burn/start-and-stop",
        "Apollo 16 descent engine (NTRS 19740024177), RL10 (NTRS 19970010379), J-2 (AS-504)",
        start_and_stop,
    ),
    Rig::new(
        "burn/running-dry",
        "Conservation of mass, and NIST WebBook for the vapour",
        running_dry,
    ),
    Rig::new(
        "burn/cold-gas",
        "NASA TM-102118 (1989) table III; NASA TM-113127 (1997) tables I and II",
        cold_gas,
    ),
    Rig::new(
        "burn/separation",
        "Schmucker 1974, NASA TM X-64890, tables A-4 to A-11, ntrs.nasa.gov/citations/19750003989",
        separation,
    ),
    Rig::new(
        "burn/jet-on-plate",
        "Hrycak 1970, NASA TN D-5690; Phares 2000; Donaldson 1967; Mars landers in crates/oxel-burn/data",
        jet_on_plate,
    ),
    Rig::new(
        "burn/sand-crater",
        "Donahue 2005, Metzger 2009, Sonar 2024, Haehnel 2008, Alexander 1966, links in crates/oxel-burn/data",
        sand_crater,
    ),
    Rig::new(
        "burn/moon-landing",
        "Metzger 2024, arxiv.org/abs/2403.18584, for Apollo 16; Chandrayaan-3; Morris 2010",
        moon_landing,
    ),
    Rig::new(
        "burn/water-hollow",
        "Banks and Chandrasekhara 1963; Liu, Zhang and Liu 2020, hrcak.srce.hr/file/344172",
        water_hollow,
    ),
    Rig::new(
        "burn/ground-sand",
        "Alexander, Roberds and Scott 1966, ntrs.nasa.gov/citations/19660026653",
        ground_sand,
    ),
    Rig::new(
        "burn/ground-water",
        "Banks and Chandrasekhara 1963, and conservation of water",
        ground_water,
    ),
    Rig::new(
        "burn/ground-snow",
        "Conservation of heat and of snow",
        ground_snow,
    ),
    Rig::new(
        "burn/hover",
        "Conservation of momentum, sand, snow and water under an engine of 12 kN",
        hover,
    ),
    Rig::new(
        "burn/any-step",
        "The same runs at the finest step",
        any_step,
    ),
    Rig::new(
        "burn/ship-engines",
        "Design targets of the ship's main methalox engine",
        makes,
    ),
    Rig::new(
        "burn/shock-cells",
        "Norum and Seiner 1982, NASA TM-84521, appendix A, ntrs.nasa.gov/citations/19820025274",
        shock_cells,
    ),
    Rig::new(
        "burn/hot-walls",
        "NASA TP-1999-208522 table VI; Quentmeyer, ntrs.nasa.gov/citations/19940008097; SSME",
        hot_walls,
    ),
    Rig::new(
        "burn/petrol-stand",
        "EPA tests of a GM 4.3 L V6 (2018) and a Mazda 2.5 L (2023); Yamaha F115 (2016)",
        petrol_stand,
    ),
    Rig::new(
        "burn/petrol-altitude",
        "Gove 1928, NACA TR-295, figure 3, Liberty 12 in flight, ntrs.nasa.gov/citations/19930091364",
        petrol_altitude,
    ),
    Rig::new(
        "burn/petrol-running",
        "EPA tests of a GM 4.3 L V6 at warm idle (2018)",
        petrol_running,
    ),
    Rig::new(
        "burn/pickup-of-the-game",
        "EPA test cars of 2012 and 2016; Car and Driver, test of a Chevrolet Colorado V6 (2017)",
        pickup_of_the_game,
    ),
    Rig::new(
        "burn/pickup",
        "Edmunds 2013, track test of a 5.3 L Silverado; EPA test of its 6L80 gearbox (2018)",
        pickup,
    ),
    Rig::new(
        "burn/cost",
        "0.1 ms of a tick for a ship of 28 engines",
        cost,
    )
    .slow(),
];

static TARGETS: LazyLock<Targets> =
    LazyLock::new(|| Targets::read(include_str!("../../../oxel-burn/data/expected.json")));
static GAS: LazyLock<Gas> = LazyLock::new(Gas::nasa);
static METHALOX: LazyLock<Arc<Table>> =
    LazyLock::new(|| Arc::new(Table::pair(&GAS, METHANE, OXYGEN)));
static HYDROLOX: LazyLock<Arc<Table>> =
    LazyLock::new(|| Arc::new(Table::pair(&GAS, HYDROGEN, OXYGEN)));
static STORABLE: LazyLock<Arc<Table>> =
    LazyLock::new(|| Arc::new(Table::pair(&GAS, AEROZINE, N2O4)));

const SEA: f64 = 101_325.;

fn equilibrium(b: &mut Bench) {
    let (mut worst, mut shares) = ([0f64; 2], 0f64);
    for line in include_str!("../../../oxel-burn/data/cea.tsv")
        .lines()
        .skip(1)
    {
        let w: Vec<&str> = line.split('\t').collect();
        let v: Vec<f64> = w[2..]
            .iter()
            .map(|x| {
                x.parse()
                    .expect("cea.tsv holds numbers from the third column on")
            })
            .collect();
        let [ratio, pc, area] = [v[0], v[1], v[2]];
        let t = if w[1] == "H2/O2" {
            &HYDROLOX
        } else {
            &METHALOX
        };
        let live = rocket(&GAS, &t.mix(ratio), pc, &[area], None);
        let place = t.place(ratio, 1.);
        let (c, e) = (t.chamber(place, pc), t.exit(place, pc, area));
        let read = [c.t, c.cstar, e.speed + (-e.fall).exp() * area * c.cstar];
        let solved = [live.chamber.t, live.cstar, live.vacuum(0)];
        if w[0] == "named" {
            let id = match (w[1], ratio, pc, area) {
                ("CH4/O2", 3.4, 1e7, 40.) => "b-ch4",
                ("H2/O2", 6., 4e6, 61.) => "b-h2",
                _ => continue,
            };
            b.target(&TARGETS, &format!("{id}-t"), read[0]);
            b.target(&TARGETS, &format!("{id}-isp"), read[2] / G0);
            continue;
        }
        let expected = [v[3], v[6], v[7]];
        for (worst, got) in worst.iter_mut().zip([solved, read]) {
            let off = got
                .iter()
                .zip(expected)
                .map(|(g, e)| (g / e - 1.).abs() * 100.);
            *worst = off.fold(*worst, f64::max);
        }
        for (i, name) in GASES.iter().enumerate() {
            let two = [GAS.share(&live.chamber, name), c.shares[i]];
            shares = two.iter().fold(shares, |s, g| s.max((g - v[12 + i]).abs()));
        }
    }
    b.target(&TARGETS, "b-solver", worst[0]);
    b.target(&TARGETS, "b-table", worst[1]);
    b.target(&TARGETS, "b-species", shares);
    b.target(&TARGETS, "b-table-size", METHALOX.bytes() as f64 / 1e3);
}

/// An engine known by its flow in kg/s, chamber pressure, mixture and area ratio.
fn by_flow(t: &Table, [flow, pc, ratio, area]: [f64; 4], outside: f64) -> Jet {
    let mut throat = flow * 2000. / pc;
    let run = |throat| sheet(t, pc, ratio, Nozzle { throat, area }, outside);
    for _ in 0..8 {
        throat *= flow / run(throat).flow;
    }
    run(throat)
}

fn thrust(b: &mut Bench) {
    let impulse = |j: Jet| j.thrust / j.flow / G0;
    let shuttle = |outside| by_flow(&HYDROLOX, [514.5, 206.4e5, 6.03, 69.], outside);
    b.target(&TARGETS, "n-rs25-vac", shuttle(0.).thrust / 1e3);
    b.target(&TARGETS, "n-rs25-sl", shuttle(SEA).thrust / 1e3);
    let old = by_flow(&HYDROLOX, [472., 189.4e5, 6., 77.5], SEA);
    b.target(&TARGETS, "n-rs25-attached", f64::from(old.attached));
    let vacuum = [
        ("n-rcs", &METHALOX, [0.1433, 12.07e5, 2.5, 80.]),
        ("n-rcs-45", &METHALOX, [0.1433, 12.07e5, 2.5, 45.]),
        ("n-ascent", &METHALOX, [7.26, 13.8e5, 3., 129.]),
        ("n-j2", &HYDROLOX, [215.6, 47e5, 4.905, 27.5]),
        ("n-rl10a", &HYDROLOX, [16.86, 32.7e5, 5., 61.]),
        ("n-rl10b", &HYDROLOX, [24.1, 44e5, 5.88, 280.]),
        ("n-lm", &STORABLE, [14.56, 7.23e5, 1.597, 54.]),
    ];
    for (id, table, engine) in vacuum {
        b.target(&TARGETS, id, impulse(by_flow(table, engine, 0.)));
    }
    let lunar = Nozzle {
        throat: 0.034_697,
        area: 54.,
    };
    let mut pc = 7e5;
    for _ in 0..8 {
        pc *= 14.56 / sheet(&STORABLE, pc, 1.597, lunar, 0.).flow;
    }
    b.target(&TARGETS, "n-lm-pc", pc / 1e5);
    let raptor = |outside| by_flow(&METHALOX, [710., 300e5, 3.6, 34.], outside);
    // The maker's figure for a vacuum most likely belongs to another nozzle.
    // From geometry alone the ratio is 0.94.
    let mixed = "the maker's two figures most likely belong to two different nozzles";
    b.target(&TARGETS, "n-raptor-sl", impulse(raptor(SEA)))
        .gap(mixed);
    b.target(
        &TARGETS,
        "n-raptor-ratio",
        raptor(SEA).thrust / raptor(0.).thrust,
    )
    .gap(mixed);
    b.target(&TARGETS, "n-separate-mach-3", leaves(3.));
    b.target(&TARGETS, "n-separate-mach-4", leaves(4.));
}

/// An engine on a stand in a vacuum, with tanks of its own.
struct Stand {
    design: Design,
    engine: Engine,
    tanks: Vec<Tank>,
    step: f64,
}
impl Stand {
    fn new(design: Design, tanks: [Tank; 2]) -> Self {
        Self {
            design,
            engine: Engine::default(),
            tanks: tanks.into(),
            step: tick(),
        }
    }
    fn run(&mut self, order: f64, seconds: f64, mut see: impl FnMut(f64, &Self)) {
        self.push(order, seconds, |at, s, _| see(at, s));
    }
    /// N s that it gives meanwhile.
    fn push(&mut self, order: f64, seconds: f64, mut see: impl FnMut(f64, &Self, Ran)) -> f64 {
        let (mut push, step) = (0., self.step);
        for i in 0..(seconds / step + 1e-6) as usize {
            let ran = self
                .engine
                .step(&self.design, &mut self.tanks, [0, 1], order, 0., step);
            push += ran.push;
            for k in &mut self.tanks {
                k.step(step, self.engine.lit);
            }
            see((i + 1) as f64 * step, self, ran);
        }
        push
    }
    /// Seconds until thrust passes a share of `set` in N.
    fn until(&mut self, order: f64, set: f64, share: f64) -> f64 {
        let mut at = f64::NAN;
        self.run(order, 8., |s, k| {
            if at.is_nan() && (k.engine.jet.thrust > share * set) == (order > 0.) {
                at = s;
            }
        });
        at
    }
    /// kg in tanks and pipes.
    fn mass(&self) -> f64 {
        self.tanks.iter().map(Tank::mass).sum::<f64>() + self.engine.held(&self.design)
    }
}

/// The descent engine of the lunar module.
fn lunar_module() -> Stand {
    let mut d = Design::liquid(STORABLE.clone(), 43.9e3, 7.23e5, 1.597, 54.);
    (d.feed, d.rate) = (15.4e5, 0.87);
    let tank = |mass, dense, kg| Tank::new(Fluid::storable(mass, dense), 293., kg, 1.1, 15.4e5);
    Stand::new(d, [tank(92., 1443., 5000.), tank(42., 900., 3100.)])
}
/// Oxygen and methane for an engine that its tanks push.
fn small_tanks(feed: f64) -> [Tank; 2] {
    [
        Tank::new(Fluid::oxygen(), 95., 600., 1.05, feed),
        Tank::new(Fluid::methane(), 112., 200., 1.05, feed),
    ]
}
/// NASA's methane engine for a lander, 24.5 kN.
fn ascent() -> Design {
    let d = Design::liquid(METHALOX.clone(), 24.5e3, 13.8e5, 3., 129.);
    Design { feed: 22e5, ..d }
}

/// An engine of a lander or an upper stage, `[N, Pa, ratio, area]`, whose pumps
/// live on hydrogen.
fn pumped([thrust, pc, ratio, area]: [f64; 4], bottle: f64) -> Stand {
    let d = Design::liquid(HYDROLOX.clone(), thrust, pc, ratio, area);
    let hydrogen = Fluid::storable(2.016, 70.);
    let tanks = [
        Tank::new(Fluid::oxygen(), 90.2, 4e4, 1.05, 2.5e5),
        Tank::new(hydrogen, 20.3, 1e4, 1.05, 2.5e5),
    ];
    // Fitted to the starts of RL10.
    let pump = Pump {
        inertia: 0.25,
        bottle,
    };
    Stand::new(d.pumped(pump, 2.5e5), tanks)
}

fn start_and_stop(b: &mut Bench) {
    let full = 43.9e3;
    let mut warm = lunar_module();
    warm.run(0.13, 6., |_, _| ());
    let low = warm.engine.jet.thrust;
    let mut lm = lunar_module();
    b.target(&TARGETS, "l-lm-start", lm.until(0.13, low, 0.9));
    b.target(&TARGETS, "l-lm-throttle", lm.until(1., full, 0.98));
    b.target(&TARGETS, "l-lm-stop", lm.until(0., full, 0.1));
    lm.run(0.265, 6., |_, _| ());
    let set = lm.engine.jet.thrust;
    b.target(&TARGETS, "l-lm-stop-low", lm.until(0., set, 0.1))
        .gap("fuel left in the pipes boils out slowly, which the model leaves out");

    let mut rl10 = pumped([73.4e3, 32.7e5, 5., 61.], 0.);
    b.target(&TARGETS, "l-rl10-start", rl10.until(1., 73.4e3, 0.9));
    let mut j2 = pumped([1e6, 52e5, 5.5, 27.5], 0.3);
    // As measured on S-IVB-506N, from the moment that the bottle opens. The model
    // gives the valve of the fuel the same 2.05 s, which took 0.1.
    (j2.design.lag, j2.design.valve) = ([0.54, 0.], 2.05);
    b.target(&TARGETS, "l-j2-start", j2.until(1., 1e6, 0.9));
    let mut small = Stand::new(ascent(), small_tanks(22e5));
    let mut curve = vec![];
    let mut at = f64::NAN;
    small.run(1., 2., |s, k| {
        curve.push([s, k.engine.jet.thrust]);
        if at.is_nan() && k.engine.jet.thrust > 0.9 * 24.5e3 {
            at = s;
        }
    });
    b.target(&TARGETS, "l-small-start", at);
    b.curve("start of a small engine", ["s", "N"], curve);
}

/// Methane runs out first. The books must close all the way.
fn running_dry(b: &mut Bench) {
    b.target(
        &TARGETS,
        "l-vapour-methane",
        Fluid::methane().vapour(125.17) / 1e5,
    );
    b.target(
        &TARGETS,
        "l-vapour-oxygen",
        Fluid::oxygen().vapour(109.86) / 1e5,
    );
    let [oxygen, _] = small_tanks(22e5);
    let methane = Tank::new(Fluid::methane(), 112., 25., 1.3, 22e5);
    let mut k = Stand::new(ascent(), [oxygen, methane]);
    let before = k.mass();
    let (mut out, mut worst, mut time) = (0., 0f64, 0.);
    let (mut lit, mut dark, mut curve) = (0f64, 0f64, vec![]);
    for (order, seconds) in [(1., 6.), (0.3, 6.), (1., 12.), (0., 3.)] {
        k.push(order, seconds, |_, k, ran| {
            out += ran.kg;
            time += tick();
            worst = worst.max((k.mass() + out - before).abs() / before);
            let thrust = k.engine.jet.thrust;
            if k.engine.lit {
                lit = lit.max(thrust)
            } else {
                dark = dark.max(thrust)
            }
            curve.push([time, thrust]);
        });
    }
    b.target(&TARGETS, "l-books", worst);
    // Cold oxygen still pushes through the nozzle, much weaker than the flame.
    b.within(
        "thrust of cold oxygen over that of the flame",
        "1",
        dark / lit,
        0.05..=0.4,
    )
    .must();
    b.curve("methane runs dry", ["s", "N"], curve);
}

/// Mean of |got / measured - 1|, in %.
fn mean_error(pairs: impl IntoIterator<Item = [f64; 2]>) -> f64 {
    let (mut sum, mut n) = (0., 0.);
    for [got, measured] in pairs {
        sum += (got / measured - 1.).abs() * 100.;
        n += 1.;
    }
    sum / n
}

fn cold_gas(b: &mut Bench) {
    // Pa, g/s and s of impulse. The throat of the smaller one is nominal, so its
    // flow says little.
    let resistojet = [
        [68.9e3, 0.11, 74.],
        [137.8e3, 0.25, 74.],
        [206.8e3, 0.38, 74.],
        [310e3, 0.58, 72.],
    ];
    let small = [
        [238.9e3, 0.158, 74.2],
        [210.4e3, 0.138, 74.2],
        [151.8e3, 0.099, 73.9],
        [110.1e3, 0.07, 73.3],
        [66.3e3, 0.041, 71.2],
        [37e3, 0.02, 66.1],
    ];
    let run = |d: f64, area, tests: &[[f64; 3]]| {
        let throat = 0.25 * std::f64::consts::PI * d * d;
        let runs = tests.iter().map(|t| {
            let j = jet(
                Nozzle { throat, area },
                &Feed::cold(28., 1.4, 295., t[0]),
                0.,
            );
            ([j.flow * 1e3, t[1]], [j.thrust / j.flow / G0, t[2]])
        });
        let (flow, impulse): (Vec<_>, Vec<_>) = runs.unzip();
        [mean_error(flow), mean_error(impulse)]
    };
    let [flow, impulse] = run(1.016e-3, 2500., &resistojet);
    b.within(
        "mean error of flow, nitrogen, throat of 1.016 mm, 0.7 to 3.1 bar",
        "%",
        flow,
        0.0..=7.,
    );
    b.within("mean error of impulse, the same", "%", impulse, 0.0..=4.);
    let [_, impulse] = run(0.66e-3, 100., &small);
    b.within(
        "mean error of impulse, throat of 0.66 mm, 0.4 to 2.4 bar",
        "%",
        impulse,
        0.0..=3.,
    )
    .fitted();
}

/// Wall pressure over that of the air where the exhaust leaves the wall.
fn separation(b: &mut Bench) {
    // Hydrogen burns, chamber and outside in bar, measured share.
    let tests = [
        (false, 34.7, 0.94, 0.352),
        (false, 32.2, 0.94, 0.338),
        (false, 30.5, 0.94, 0.322),
        (true, 20., 0.98, 0.379),
        (true, 33.2, 0.98, 0.346),
        (true, 40.5, 0.98, 0.309),
        (true, 64.7, 0.97, 0.327),
        (true, 20.4, 0.306, 0.311),
        (true, 205., 1., 0.286),
        (true, 200., 1., 0.275),
        (true, 46., 0.97, 0.295),
        (true, 21.9, 1., 0.219),
        (true, 35.2, 1., 0.221),
        (true, 41.6, 1., 0.221),
    ];
    let nozzle = Nozzle {
        throat: 0.01,
        area: 200.,
    };
    let pairs = tests.map(|(hydrogen, pc, outside, share)| {
        let table = if hydrogen { &HYDROLOX } else { &METHALOX };
        let j = sheet(table, pc * 1e5, 5., nozzle, outside * 1e5);
        [BELL * j.p / (outside * 1e5), share]
    });
    b.within(
        "mean error of wall pressure where the flow leaves, eight nozzles, 20 to 205 bar",
        "%",
        mean_error(pairs),
        0.0..=20.,
    )
    .gap("one wall factor serves every bell, and nozzles scatter by 14 % themselves");
}

/// Air of a laboratory.
static LAB: LazyLock<Air> = LazyLock::new(|| Air::earth(SEA, 293., 0.));
/// Nothing.
static SPACE: LazyLock<Air> = LazyLock::new(|| Air::earth(0., 100., 0.));

fn jet_on_plate(b: &mut Bench) {
    // Pressure over that of the stopped jet: middle, and 1 and 2 widths out.
    for (away, middle, ring, far) in [
        (4., 0.98, 0.1, 0.025),
        (10., 0.48, 0.21, 0.035),
        (20., 0.12, 0.1, 0.045),
    ] {
        let (d, speed) = (0.00952, 60.);
        let f = Plume::pipe(d, speed, 1.4, &LAB).below(away * d, &LAB, 0.);
        let whole = 0.5 * LAB.density() * speed * speed;
        for (r, measured) in [(0., middle), (1., ring), (2., far)] {
            let what = format!(
                "pressure {r} widths out, plate {away} widths away, over the stopped jet's"
            );
            b.near(&what, "1", f.p(r * d) / whole, measured, 0.05);
        }
    }
    let peak = |f: &Footprint, h: f64| {
        (1..100)
            .map(|i| f.touch(h * f64::from(i) * 0.01).shear)
            .fold(0., f64::max)
    };
    // Phares and others from theory: 44.6 over the root of the Reynolds number.
    // Beltaos and Rajaratnam measured 0.16 in faster jets.
    for speed in [30., 150.] {
        let (d, away) = (0.01, 20.);
        let f = Plume::pipe(d, speed, 1.4, &LAB).below(away * d, &LAB, 0.);
        let whole = LAB.density() * speed * speed / (away * away);
        let reynolds = LAB.density() * speed * d / viscosity(LAB.temperature);
        b.near(
            &format!("highest shear on a smooth plate, Reynolds number {reynolds:.0}"),
            "1",
            peak(&f, away * d) / whole,
            44.6 / reynolds.sqrt(),
            0.15 * 44.6 / reynolds.sqrt(),
        );
    }

    // Heat, W/(m2 K), at 0, 25, 51 and 108 mm.
    let out = [0., 0.0254, 0.0508, 0.108];
    for (speed, away, measured) in [
        (61., 10., [403., 250., 187., 102.]),
        (213., 30., [375., 332., 261., 204.]),
    ] {
        let warm = Air {
            temperature: 320.,
            ..*LAB
        };
        let p = Plume::pipe(
            0.01298,
            speed,
            1.4,
            &Air {
                temperature: 320. - speed * speed / 2010.,
                ..*LAB
            },
        );
        let f = p.below(away * 0.01298, &warm, 0.);
        let got = out.map(|r| f.touch(r).carries);
        let what = format!("mean error of heat into a plate, {speed} m/s, {away} widths away");
        let off = mean_error((0..4).map(|i| [got[i], measured[i]]));
        let r = b.within(&what, "%", off, 0.0..=20.).fitted();
        if away > 20. {
            r.gap("a third too little heat reaches the middle so far away, reason unknown");
        }
    }

    // Landers for Mars.
    let mars = Plume {
        force: 948.,
        flow: 948. / 2300.,
        t0: 1100.,
        r: 730.,
        t: 370.,
        mach: 3.98,
        exit: 0.237,
        throat: 0.05,
        pc: 1e6,
        gamma: 1.252,
    };
    let f = mars.below(1.5, &SPACE, 0.);
    b.target(&TARGETS, "p-ground", f.p(0.));
    let (pc, area) = (
        17.65e5,
        Nozzle {
            throat: 1.,
            area: 1.,
        },
    );
    let feed = Feed::cold(28., 1.4, 300., pc);
    // Mach 5.1 in nitrogen needs 27 times the throat.
    let nozzle = Nozzle {
        throat: 206. / (1.6 * pc) / area.area,
        area: 27.,
    };
    let j = jet(nozzle, &feed, 690.);
    let p = Plume::of(&j, nozzle.throat_d(), pc, &feed.chamber);
    let mars = Air::earth(690., 293., 0.);
    let f = p.below(35. * nozzle.exit_d(), &mars, 0.);
    b.target(&TARGETS, "p-ground-mars", f.p(0.) / pc);
}

/// Blows a crater with a jet that points down. Gives what it has at each time.
fn crater(jet: &Plume, height: f64, soil: &Soil, slope: f64, times: &[f64]) -> Vec<Rings> {
    let n = 40;
    let mut k = Rings::new(*soil, G0, 2. * height / n as f64, n);
    let mut t = 0.;
    times
        .iter()
        .map(|&end| {
            while t < end {
                let f = jet.below(height + k.depth[0], &LAB, soil.grain);
                let fastest = (1..20)
                    .map(|i| soil.rate(f.touch(height * f64::from(i) * 0.03).shear, 0.))
                    .fold(1e-9, f64::max);
                let dt = (0.2 * k.width * soil.loose / fastest)
                    .min(end - t)
                    .min(0.25);
                k.step(jet, height, &LAB, dt);
                k.slide(STANDS.to_radians().tan());
                t += dt;
            }
            let mut rests = k.clone();
            rests.slide(slope.to_radians().tan());
            rests
        })
        .collect()
}
fn deepest(k: &Rings) -> f64 {
    k.depth.iter().copied().fold(0., f64::max)
}
/// m across, where a twentieth of the depth is left.
fn width(k: &Rings) -> f64 {
    let last = k.depth.iter().rposition(|d| *d > 0.05 * deepest(k));
    2. * k.width * (last.unwrap_or(0) + 1) as f64
}

fn sand_crater(b: &mut Bench) {
    // mm/s at the deepest place, 1.187 m under a pipe of 7.7 mm.
    let beds = [
        (
            Soil::sand(134e-6, 2440., 1537., G0),
            [(140., 0.13), (163., 0.21), (187., 0.28), (245., 0.44)].as_slice(),
        ),
        (
            Soil::sand(560e-6, 2600., 1560., G0),
            &[(163., 0.07), (187., 0.2), (245., 0.455)],
        ),
    ];
    for ((soil, tests), name) in beds.iter().zip(["glass of 0.13 mm", "sand of 0.56 mm"]) {
        let pairs = tests.iter().map(|&(speed, measured)| {
            let f = Plume::pipe(0.0077, speed, 1.4, &LAB).below(1.187, &LAB, soil.grain);
            let top = (1..60).map(|i| f.touch(1.187 * 0.01 * f64::from(i)).shear);
            [
                soil.rate(top.fold(0., f64::max), 0.) / soil.loose * 1e3,
                measured,
            ]
        });
        let what = format!(
            "mean error of the fastest erosion, {name}, 140 to 245 m/s from 154 widths away"
        );
        let got = mean_error(pairs);
        let r = b.within(&what, "%", got, 0.0..=30.);
        r.fitted();
        if name.starts_with("sand") {
            r.gap("one speed per grain is fitted for all sizes, and coarse sand leaves slower");
        }
    }

    // Two laboratories that blew at the same sand from 8 widths away differ by 25 %.
    let (mut depths, mut widths) = (
        std::collections::BTreeMap::<&str, Vec<[f64; 2]>>::new(),
        vec![],
    );
    let rows: Vec<(&str, Vec<f64>)> = include_str!("../../../oxel-burn/data/craters.tsv")
        .lines()
        .skip(1)
        .map(|line| {
            let (who, rest) = line
                .split_once('\t')
                .expect("a crater starts with the name of who dug it");
            let numbers = rest.split('\t').map(|x| x.parse().unwrap_or(f64::NAN));
            (who, numbers.collect())
        })
        .collect();
    // One run for all times of a series.
    for series in rows.chunk_by(|a, b| a.0 == b.0 && a.1[..9] == b.1[..9]) {
        let (who, v) = (series[0].0, &series[0].1);
        let gas = Air {
            gas: R / v[0],
            ..*LAB
        };
        let jet = Plume::pipe(v[2], v[3], v[1], &gas);
        let name = match (who, v[4] / v[2] < 25.) {
            ("sonar", true) => "beads of 1.2 mm, nozzle closer than 25 widths",
            ("sonar", false) => "beads of 1.2 mm, nozzle 28 to 56 widths away",
            ("donahue", _) => "sand of 0.19 mm, 1 to 90 s",
            _ => "three sands, 10 to 100 s",
        };
        let times: Vec<f64> = series.iter().map(|row| row.1[9]).collect();
        let soil = Soil::sand(v[5], v[6], v[7], G0);
        for (k, (_, v)) in crater(&jet, v[4], &soil, v[8], &times).iter().zip(series) {
            depths
                .entry(name)
                .or_default()
                .push([deepest(k) * 100., v[10]]);
            if v[11] > 0. {
                widths.push([width(k) * 100., v[11]]);
            }
        }
    }
    for (name, pairs) in depths {
        let r = b.within(
            &format!("mean error of depth, {name}"),
            "%",
            mean_error(pairs),
            0.0..=25.,
        );
        // So close by, the jet drills a hole as narrow as itself.
        if name.contains("closer") {
            r.gap("close by our jet drills a narrow hole three times too deep, reason unknown");
        }
    }
    b.within(
        "mean error of width, three sands, 10 to 100 s",
        "%",
        mean_error(widths),
        0.0..=25.,
    )
    .fitted();

    let soil = Soil::sand(3e-4, 2650., 1550., G0);
    let mut errors = [vec![], vec![], vec![]];
    for [psi, height, time, deep, radius, volume] in ALEXANDER {
        let k = &crater(&alexander(psi), height, &soil, 30.2, &[time])[0];
        let gone = k.taken.iter().sum::<f64>() / soil.loose * 1e3;
        errors[0].push([gone, volume]);
        errors[1].push([deepest(k), deep]);
        errors[2].push([0.5 * width(k), radius]);
    }
    let [volume, deep, radius] = errors.map(mean_error);
    let what = "mean error of volume, five craters of 20 to 130 l in a second";
    b.within(what, "%", volume, 0.0..=30.).fitted();
    // Walls stand steeper than `STANDS` while the jet blows on them.
    let steep = "steep walls that turn the gas upwards are missing, so craters spread";
    b.within("mean error of their depth", "%", deep, 0.0..=25.)
        .gap(steep);
    b.within("mean error of their radius", "%", radius, 0.0..=25.)
        .gap(steep);
}

/// A closed box of ground with a jet over its middle that blows straight down.
struct Bed {
    world: Domain,
    jets: Port<Look<Blast>>,
    slot: Slot,
    blown: Port<Blown>,
    jet: Blast,
    step: f64,
    began: Inventory,
}
/// The middle of a cell.
const MIDDLE: f64 = 0.5 * CELL;
impl Bed {
    fn new(ground: impl Geology + 'static, half: f64) -> Self {
        let mut world = Domain::new_box(ground, [[-half; 2], [half; 2]]);
        let mut jets = Look::default();
        let slot = jets.enter(vec![Blast::default()]);
        let jets = world.graph_mut().port("nozzle", "N", jets);
        let blown = world.blow("nozzle", &jets, slot);
        world.step_empty(tick(), Location::ZERO);
        Self {
            began: world.inventory(),
            world,
            jets,
            slot,
            blown,
            jet: Blast::default(),
            step: tick(),
        }
    }
    /// Height of the surface so many cells away from the middle.
    fn top(&self, x: i32, z: i32) -> f64 {
        let at = [x, z].map(|v| MIDDLE + f64::from(v) * CELL);
        let s = self.world.sample(Location::new(at[0], 0., at[1]));
        s.height + s.water
    }
    /// Turns a jet on, `height` m over the ground.
    fn blow(&mut self, plume: Plume, height: f64) {
        let top = self.top(0, 0);
        self.jet = Blast {
            from: Location::new(MIDDLE, top + height, MIDDLE),
            way: [0., -1., 0.],
            plume,
        };
        self.show();
    }
    fn show(&mut self) {
        let mut look = self.world.graph_mut().edit(&self.jets);
        look.set(self.slot, vec![self.jet]);
    }
    fn stop(&mut self) {
        self.jet.plume = Plume::default();
        self.show();
    }
    fn run(&mut self, seconds: f64) {
        for _ in 0..(seconds / self.step).round() as usize {
            self.world.step_empty(self.step, Location::ZERO);
        }
    }
    fn did(&self) -> Blown {
        *self.world.graph().look(&self.blown)
    }
    /// m³ of minerals and of water that came from nowhere or went there.
    fn lost(&self) -> [f64; 2] {
        lost(&self.world, &self.began)
    }
    /// Whether its system waits without being called.
    fn rests(&self) -> bool {
        sleeps(&self.world, "nozzle on the ground")
    }
}
fn lost(world: &Domain, began: &Inventory) -> [f64; 2] {
    let now = world.inventory();
    let minerals = (0..4).map(|k| (now.minerals_m3[k] - began.minerals_m3[k]).abs());
    let water = now.water_equivalent_m3() - began.water_equivalent_m3();
    [minerals.fold(0., f64::max), water.abs()]
}
fn sleeps(world: &Domain, name: &str) -> bool {
    let systems = world.graph().systems();
    systems.iter().any(|s| s.name == name && s.asleep)
}

/// Cold nitrogen from a rocket nozzle over dry sand: Pa inside, m, s, then m
/// deep, m of radius and l (Alexander 1966).
#[expect(clippy::approx_constant, reason = "0.318 m was measured")]
const ALEXANDER: [[f64; 6]; 5] = [
    [232., 0.57, 0.5, 0.198, 0.279, 19.],
    [171., 0.76, 1.01, 0.234, 0.216, 20.],
    [711., 0.76, 0.79, 0.318, 0.445, 77.],
    [838., 0.76, 0.8, 0.335, 0.445, 85.],
    [1113., 0.76, 1.09, 0.401, 0.457, 128.],
];
fn alexander(psi: f64) -> Plume {
    let nozzle = Nozzle {
        throat: 1.474e-4,
        area: 2.67,
    };
    let pc = psi * 6894.76;
    let feed = Feed::cold(28., 1.4, 293., pc);
    let jet = jet(nozzle, &feed, SEA);
    Plume::of(&jet, nozzle.throat_d(), pc, &feed.chamber)
}
fn dry_sand(_: [f64; 2]) -> Column {
    Column {
        soil: [0., 1.5, 0., 0.],
        moisture: 0.,
        ..Column::default()
    }
}
/// One of these craters in a world: m deep, m of radius, l, the share of the
/// thrust that the ground felt, and the bed.
fn world_crater([psi, height, time, ..]: [f64; 6], step: f64) -> ([f64; 4], Bed) {
    let mut bed = Bed::new(dry_sand, 8.);
    bed.step = step;
    let level = bed.top(0, 0);
    let plume = alexander(psi);
    bed.blow(plume, height);
    bed.run(time);
    bed.stop();
    let felt = bed.did().pressed / (plume.force * time);
    // Until all but dust has landed.
    bed.run(2.);
    let depths: Vec<f64> = (0..41 * 41)
        .map(|k| level - bed.top(k % 41 - 20, k / 41 - 20))
        .collect();
    let deep = depths.iter().copied().fold(0., f64::max);
    let hole = depths.iter().filter(|d| **d > 0.05 * deep);
    let (cells, sum) = hole.fold((0., 0.), |(n, v), d| (n + 1., v + d));
    let area = CELL * CELL;
    let radius = (cells * area / PI).sqrt();
    ([deep, radius, sum * area * 1e3, felt], bed)
}

fn ground_sand(b: &mut Bench) {
    // Volume, then depth and radius of the small and of the large ones.
    let (mut pairs, mut felt) = ([const { vec![] }; 5], vec![]);
    let mut lost = 0f64;
    for test in ALEXANDER {
        let (got, bed) = world_crater(test, tick());
        let large = if test[5] > 50. { 2 } else { 0 };
        pairs[0].push([got[2], test[5]]);
        pairs[1 + large].push([got[0], test[3]]);
        pairs[2 + large].push([got[1], test[4]]);
        felt.push(got[3]);
        lost = lost.max(bed.lost()[0]);
        if test[0] > 1000. {
            let profile = (-16..=16).map(|x| [f64::from(x) * CELL, bed.top(x, 0)]);
            b.curve("crater of 128 l", ["m", "m"], profile.collect::<Vec<_>>());
            b.within(
                "its system rests once the jet is off",
                "1",
                f64::from(bed.rests()),
                1.0..=1.,
            )
            .must();
        }
    }
    let [volume, small_deep, small_wide, deep, wide] = pairs.map(mean_error);
    for (what, got, small) in [
        (
            "volume, five craters of 20 to 130 l in a second",
            volume,
            false,
        ),
        ("depth, three of 77 to 128 l", deep, false),
        ("radius, three of 77 to 128 l", wide, false),
        ("depth, two of 20 l", small_deep, true),
        ("radius, two of 20 l", small_wide, true),
    ] {
        let r = b.within(&format!("mean error of {what}"), "%", got, 0.0..=25.);
        if small {
            r.gap("the crater is only four cells of the ground wide");
        }
    }
    let least = felt.iter().copied().fold(1., f64::min);
    let most = felt.iter().copied().fold(0., f64::max);
    b.within(
        "least push on the ground over the thrust",
        "1",
        least,
        0.9..=1.1,
    );
    b.within(
        "most push on the ground over the thrust",
        "1",
        most,
        0.9..=1.1,
    );
    b.within("sand made or lost", "m3", lost, 0.0..=1e-9).must();
}

fn ground_water(b: &mut Bench) {
    let pool = |_: [f64; 2]| Column {
        height: -1.5,
        water_level: Some(0.),
        ..Column::default()
    };
    // Fresh air from a pipe of 30 cm, three metres up.
    let (d, height) = (0.3, 3.);
    let mut lost = 0f64;
    for speed in [15., 30., 60.] {
        let plume = Plume::pipe(d, speed, 1.4, &LAB);
        let mut bed = Bed::new(pool, 5.);
        let level = bed.top(0, 0);
        bed.blow(plume, height);
        bed.run(2.);
        let (mut deep, n) = (0f64, ticks(2.));
        let before = bed.did();
        for _ in 0..n {
            bed.run(tick());
            deep += (level - bed.top(0, 0)) / f64::from(n);
        }
        let did = bed.did();
        let time = f64::from(n) * tick();
        let top = plume.below(height, &LAB, 0.).p(0.);
        b.near(
            &format!("depth of the hollow over that of the law of 282 tests, {speed} m/s"),
            "1",
            deep / hollow(top, height, 998., G0),
            1.,
            0.2,
        );
        let felt = (did.pressed - before.pressed) / (plume.force * time);
        b.near(
            &format!("push on the water over the thrust, {speed} m/s"),
            "1",
            felt,
            1.,
            0.1,
        );
        let sheds = 1000. * (did.spray - before.spray) / time;
        if top < spray_onset(height) {
            b.within("spray below the onset of 100 Pa", "kg/s", sheds, 0.0..=0.);
        } else if speed < 50. {
            let what = "spray above it over that of the law of Subagyo";
            b.near(what, "1", sheds / torn(&plume, top), 1., 0.15);
        }
        lost = lost.max(bed.lost()[1]);
    }
    b.within("water made or lost", "m3", lost, 0.0..=1e-9)
        .must();
}

/// 30 cm of fresh snow on rock, at a temperature in °C.
struct Fresh(f64);
impl Geology for Fresh {
    fn column(&self, _: [i128; 2]) -> Column {
        Column {
            snow_depth: 0.3,
            snow_density: 150.,
            ..Column::default()
        }
    }
    fn temperature(&self) -> f64 {
        self.0
    }
}
fn ground_snow(b: &mut Bench) {
    // The exhaust of the engine that lands the first ship, over snow that thaws.
    let hot = {
        let d = landing_engine(&METHALOX);
        let feed = Feed::burnt(&METHALOX, 0.5, d.pc);
        let j = jet(d.nozzle, &feed, SEA);
        Plume::of(&j, d.nozzle.throat_d(), d.pc, &feed.chamber)
    };
    let mut bed = Bed::new(Fresh(0.), 10.);
    bed.blow(hot, 6.);
    bed.run(2.);
    let did = bed.did();
    let fuses = did.heat / (1000. * did.melt) * 1e-3;
    b.near("heat that melts snow", "kJ/kg", fuses, 334., 5.)
        .must();
    b.near(
        "push on the snow over the thrust, exhaust of 6 kN",
        "1",
        did.pressed / (2. * hot.force),
        1.,
        0.1,
    );
    let mut lost = bed.lost()[1];

    // Cold air over dry snow. The law of the wind, summed up over level snow,
    // says what leaves at first.
    let cold = Air::earth(SEA, 263.15, 0.);
    let (blower, height) = (Plume::pipe(0.3, 110., 1.4, &cold), 3.);
    let mut bed = Bed::new(Fresh(-10.), 8.);
    bed.world.set_weather(0., -10., false);
    bed.blow(blower, height);
    bed.run(0.25);
    let did = bed.did();
    let snow = oxel_soil::snow::Snow {
        depth: 0.3,
        swe: 0.045,
        temperature: -10.,
        ..Default::default()
    };
    let onset = 1.3 * snow.drifts_at().powi(2);
    let feels = blower.below(height, &cold, 5e-4);
    let leaves = |i: i32| {
        let r = 0.01 * (f64::from(i) + 0.5);
        2. * PI * r * 0.01 * (feels.touch(r).shear - onset).max(0.) / TAKES
    };
    let law: f64 = (0..800).map(leaves).sum();
    b.near(
        "snow that leaves at first over what the law gives on level snow",
        "1",
        did.snow / 0.25 / law,
        1.,
        0.25,
    );
    b.within("melt under cold air", "m3", did.melt, 0.0..=0.)
        .must();
    lost = lost.max(bed.lost()[1]);
    b.within("water and snow made or lost", "m3", lost, 0.0..=1e-9)
        .must();
}

/// The engine that lands the first ship glides over sand, snow and a pool.
fn hover(b: &mut Bench) {
    let ground = |[x, _]: [f64; 2]| {
        let mut c = Column::default();
        match x {
            x if x < -4. => (c.soil, c.moisture) = ([0., 1.5, 0., 0.], 0.),
            x if x < 4. => (c.height, c.snow_depth) = (-0.3, 0.3),
            _ => (c.height, c.water_level) = (-1.5, Some(0.)),
        }
        c
    };
    let mut world = Domain::new_box(ground, [[-13., -7.], [16., 7.]]);
    let ports = world.ports();
    let d = Arc::new(landing_engine(&METHALOX));
    let craft = Craft {
        mounts: vec![Mount {
            design: d.clone(),
            at: [0.; 3],
            way: [0., -1., 0.],
            leans: 0.,
            from: [0, 1],
        }],
        tanks: small_tanks(d.feed).map(|k| (k, [0.; 3])).into(),
        dry: (1200., [0.; 3]),
        up: [0., 1., 0.],
    };
    let hangs = |s: f64| Body {
        at: Location::new(-8. + 4. * s, 5., 0.),
        twist: [4., 0., 0., 0., 0., 0.],
        ..Body::default()
    };
    let slot = world.graph_mut().edit(&ports.bodies).enter(vec![hangs(0.)]);
    let ship = engines(world.graph_mut(), &ports, "ship", slot, craft);
    let blown = world.blow("ship", &ship.blasts, ship.slot);
    world.step_empty(tick(), Location::ZERO);
    let began = world.inventory();
    world.graph_mut().edit(&ship.orders)[0].throttle = 1.;
    let mut push = 0.;
    let mut over = [Blown::default(); 3];
    for i in 0..ticks(4.) {
        let s = f64::from(i) * tick();
        world
            .graph_mut()
            .edit(&ports.bodies)
            .set(slot, vec![hangs(s)]);
        world.step_empty(tick(), Location::ZERO);
        push += world.graph().look(&ship.engines)[0].jet.thrust * tick();
        let k = if s < 1. { 0 } else { usize::from(s >= 3.) + 1 };
        over[k] = *world.graph().look(&blown);
    }
    world.graph_mut().edit(&ship.orders)[0].throttle = 0.;
    (0..ticks(3.)).for_each(|_| world.step_empty(tick(), Location::ZERO));
    let [sand, snow, all] = over;
    b.within(
        "sand thrown in the first second",
        "kg",
        sand.soil,
        20.0..=f64::INFINITY,
    );
    b.within(
        "snow thrown in the next two",
        "kg",
        snow.snow - sand.snow,
        20.0..=f64::INFINITY,
    );
    b.within(
        "snow melted meanwhile",
        "kg",
        1e3 * snow.melt,
        1.0..=f64::INFINITY,
    );
    b.within(
        "spray in the last",
        "kg",
        1e3 * (all.spray - snow.spray),
        1.0..=f64::INFINITY,
    );
    b.near(
        "push on all three over that of the engine",
        "1",
        all.pressed / push,
        1.,
        0.1,
    );
    let lost = lost(&world, &began);
    b.within("minerals made or lost", "m3", lost[0], 0.0..=1e-9)
        .must();
    // Some drops fly over the walls.
    let gone = lost[1] / (all.spray + all.snow * 1e-3) * 100.;
    b.within("water lost of what was thrown", "%", gone, 0.0..=0.1)
        .must();
    let rests = ["ship", "ship on the ground"].map(|name| sleeps(&world, name));
    b.within(
        "engine and ground rest after it stops",
        "1",
        f64::from(rests[0] && rests[1]),
        1.0..=1.,
    )
    .must();
}

/// The same with steps from 1/240 to 1/10 s, against the finest.
fn any_step(b: &mut Bench) {
    let steps = [240., 144., 60., 30., 20., 10.];
    let mut off = |what: &str, range: f64, run: &dyn Fn(f64) -> f64| {
        let got = steps.map(|hz| [hz, run(1. / hz)]);
        let worst = got.iter().map(|g| (g[1] / got[0][1] - 1.).abs() * 100.);
        let what = format!("most that a step changes {what}");
        b.within(&what, "%", worst.fold(0., f64::max), 0.0..=range)
            .must();
        b.curve(&what, ["1/s", ""], got.to_vec());
    };
    let first = |mut s: Stand, step: f64| {
        s.step = step;
        s.push(1., 3., |_, _, _| ()) + s.push(0., 1., |_, _, _| ())
    };
    off(
        "the push of a lander's engine from start to stop",
        2.,
        &|step| first(lunar_module(), step),
    );
    off("the same with pumps", 2., &|step| {
        first(pumped([73.4e3, 32.7e5, 5., 61.], 0.), step)
    });
    off("a pickup's time to 60 mph", 2., &|step| {
        let mut car = Car::tested();
        car.step = step;
        let (mut s, mut before) = (0., 0.);
        while car.speed < 60. * 0.447_04 {
            before = car.speed;
            car.step(Lever::Drive, 1.);
            s += step;
        }
        s - step * (car.speed - 60. * 0.447_04) / (car.speed - before)
    });
    // The world takes 1/60 s at most today.
    let volume = |hz: f64| world_crater(ALEXANDER[2], 1. / hz).0[2];
    let worst = (volume(120.) / volume(60.) - 1.).abs() * 100.;
    b.within(
        "most that a step of 1/120 s changes a crater of 77 l",
        "%",
        worst,
        0.0..=5.,
    );
}

/// The exhaust of engines that hold a lander over the Moon, on storable fuel.
fn over_moon(full: Nozzle, force: f64) -> Plume {
    let place = STORABLE.place(1.597, 1.);
    let mut pc = 3e5;
    let mut run = |_| {
        let feed = Feed::burnt(&STORABLE, place, pc);
        let j = jet(full, &feed, 0.);
        let p = Plume::of(&j, full.throat_d(), pc, &feed.chamber);
        pc *= force / j.thrust;
        p
    };
    (0..8).map(&mut run).last().expect("it runs eight times")
}
/// m of height at which the ground first bears no more.
fn first_dust(p: &Plume) -> f64 {
    let bears = |h: f64| {
        let f = p.below(h, &SPACE, MOON.grain);
        (1..60).all(|i| f.touch(h * f64::from(i) * 0.05).shear < MOON.onset)
    };
    let (mut low, mut high) = (0.5, 200.);
    for _ in 0..40 {
        let m = 0.5 * (low + high);
        if bears(m) { high = m } else { low = m }
    }
    high
}
/// Comes down at 1 m/s from 45 m. Returns the ground and kg gone by height.
fn land(p: &Plume) -> (Rings, Vec<[f64; 2]>) {
    let mut k = Rings::new(MOON, 0., 0.25, 200);
    let (mut gone, dt) = (0., 2. * tick());
    let path = (0..)
        .map(|i| 45. - f64::from(i) * dt)
        .take_while(|h| *h > 1.5)
        .map(|h| {
            gone += k.step(p, h, &SPACE, dt)[0];
            [h, gone]
        })
        .collect();
    (k, path)
}

fn moon_landing(b: &mut Bench) {
    let lunar = Nozzle {
        throat: 0.034_697,
        area: 54.,
    };
    let apollo = over_moon(lunar, 12.15e3);
    b.target(&TARGETS, "p-onset-16", first_dust(&apollo));
    let (k, path) = land(&apollo);
    let gone = path.last().expect("the way down has steps")[1];
    // The speed that grains take was fitted on Earth, so this one is held out.
    b.target(&TARGETS, "p-mass-16", gone / 1e3).use_ = crate::Use::HeldOut;
    let by = |h: f64| {
        path.iter()
            .find(|p| p[0] <= h)
            .expect("the way down ends at 1.5 m")[1]
            / gone
    };
    let late = "too little soil leaves while the lander is high, reason unknown";
    b.target(&TARGETS, "p-share-20", by(20.)).gap(late);
    b.target(&TARGETS, "p-share-11", by(11.2)).gap(late);
    b.target(&TARGETS, "p-depth", deepest(&k) * 100.);
    let last = k
        .depth
        .iter()
        .rposition(|d| *d > 1e-3)
        .expect("the jet digs somewhere");
    b.target(&TARGETS, "p-reach", last as f64 * k.width);
    b.curve("soil gone by height", ["m", "kg"], path);

    let small = Nozzle {
        throat: 0.004,
        area: 54.,
    };
    let chandrayaan = over_moon(small, 1.5e3);
    b.target(&TARGETS, "p-onset-ch3", first_dust(&chandrayaan));
    let (_, path) = land(&chandrayaan);
    b.target(
        &TARGETS,
        "p-mass-ch3",
        path.last().expect("the way down has steps")[1] / 1e3,
    );

    // Mass: what left the ground is what was taken from it. Force: what the rings
    // feel and what passes beyond them is the thrust.
    let mut again = Rings::new(MOON, 0., 0.25, 200);
    let mut worst = 0f64;
    let mut out = 0.;
    for i in 0..40 {
        let h = 41. - f64::from(i);
        let [gone, force] = again.step(&apollo, h, &SPACE, 1.);
        out += gone;
        let f = apollo.below(h + again.depth[0], &SPACE, MOON.grain);
        let beyond = apollo.force * (1. - f.within(50.));
        worst = worst.max(((force + beyond) / apollo.force - 1.).abs());
        worst = worst.max((again.taken.iter().sum::<f64>() - out).abs() / out.max(1.));
    }
    b.target(&TARGETS, "p-books", worst);

    let strong = Plume {
        force: 44.5e3,
        flow: 14.8,
        t0: 2857.,
        r: 489.,
        t: 560.,
        mach: 5.,
        exit: 1.,
        throat: 0.2,
        pc: 8e5,
        gamma: 1.33,
    };
    let f = strong.below(5., &SPACE, MOON.grain);
    b.target(&TARGETS, "p-speed", fling(&f, 30e-6, 3000., 1.6, 10.))
        .gap("grains fly at a third of the speed that simulations give, reason unknown");
}

fn water_hollow(b: &mut Bench) {
    let (d, height) = (0.003, 0.07);
    let depth = |speed: f64| {
        let p = Plume::pipe(d, speed, 1.4, &LAB);
        hollow(p.below(height, &LAB, 0.).p(0.), height, 998., G0)
    };
    let p = Plume::pipe(d, 60., 1.4, &LAB);
    let x = depth(60.) / height;
    let push = p.force / (998. * G0 * height.powi(3));
    b.target(&TARGETS, "p-water", x * (1. + x).powi(2) / push);
    for (speed, mm, spread) in [
        (39., 9., 1.),
        (59., 17., 1.5),
        (69., 21.5, 2.),
        (79., 25., 2.3),
        (98., 45., 3.5),
    ] {
        let r = b.near(
            &format!("depth under a pipe of 3 mm, 70 mm away, {speed} m/s"),
            "mm",
            depth(speed) * 1e3,
            mm,
            spread,
        );
        if speed > 90. {
            r.gap("the law knows no spray, and a spraying hollow goes deeper");
        }
    }
    // The speed at which drops fly.
    for (mm, low, high) in [
        (50., 44., 54.),
        (70., 54., 61.),
        (100., 64., 72.),
        (200., 93., 97.),
    ] {
        let h: f64 = mm / 1e3;
        let mut speed = 10.;
        while Plume::pipe(d, speed, 1.4, &LAB).below(h, &LAB, 0.).p(0.) < spray_onset(h) {
            speed += 0.5;
        }
        let what = format!("speed that raises spray, 3 mm pipe, {mm} mm away");
        let r = b.within(&what, "m/s", speed, low..=high);
        // Open water and this small pipe disagree on where one law gives way to
        // the other.
        if h > 0.15 {
            r.gap("the limit of 100 Pa from open water is too high for this pipe");
        } else {
            r.fitted();
        }
    }
}

/// The Mazda of the tests.
fn four() -> Make {
    Make::petrol(&GAS, 2.488e-3, 4., 13., rpm(6500.))
}

fn petrol_stand(b: &mut Bench) {
    let (big, small) = (Make::v6(&GAS), four());
    let lv3 = Test::read(include_str!("../../../oxel-burn/data/epa-lv3.tsv"));
    let mazda = Test::read(include_str!("../../../oxel-burn/data/epa-mazda.tsv"));
    for (id, make, tests) in [
        ("c-v6-torque", &big, &lv3),
        ("c-4cyl-torque", &small, &mazda),
    ] {
        let strong =
            |t: &&Test| t.burns() && t.torque * 4. * std::f64::consts::PI / make.size > 1.5e5;
        let pairs = tests.iter().filter(strong).map(|t| {
            let made = make.burning(t.fuel, t.ratio, t.p, t.speed);
            [made.torque, t.torque]
        });
        b.target(&TARGETS, id, mean_error(pairs));
    }
    // The pressures in the manifolds of the two stands with the throttle open.
    let full = |make: &Make, p, n| make.at(p, 0.88, rpm(n)).torque;
    for n in [1000., 2000., 3000.] {
        b.target(&TARGETS, &format!("c-v6-full-{n}"), full(&big, 0.89e5, n));
    }
    // Through the throttle, in dry air of 99 kPa and 25 °C.
    let standard = Air::earth(99e3, 298., 0.);
    let rated = |make: &Make, n| held(make, standard, 1., rpm(n)).torque;
    b.target(&TARGETS, "c-v6-peak", rated(&big, 5300.) * rpm(5300.) / 1e3)
        .fitted();
    let other = Make::petrol(&GAS, 5.328e-3, 8., 11., rpm(6000.));
    let sea = Make::outboard(&GAS);
    for (what, make, n, torque) in [
        ("GM 4.3 L, 3900", &big, 3900., 413.),
        ("GM 5.3 L, 4100", &other, 4100., 519.),
        ("GM 5.3 L, 5600", &other, 5600., 452.),
        ("Mazda 2.5 L, 4000", &small, 4000., 252.),
        ("Mazda 2.5 L, 6000", &small, 6000., 222.),
        ("Yamaha F115, 5800", &sea, 5800., 139.),
    ] {
        let what = format!("rated torque, {what} rev/min");
        let r = b.near(&what, "N m", rated(make, n), torque, 0.1 * torque);
        if n == 5600. {
            r.fitted();
        }
    }
    for n in [1500., 3000., 4000.] {
        b.target(
            &TARGETS,
            &format!("c-4cyl-full-{n}"),
            full(&small, 0.97e5, n),
        );
    }
    for (id, p, n) in [
        ("c-drag-2000", 17.9e3, 2000.),
        ("c-drag-3500", 19.7e3, 3500.),
    ] {
        b.target(&TARGETS, id, big.burning(0., 1., p, rpm(n)).torque);
    }
    let holds = |make: &Make, torque: f64, ratio, n| {
        let (mut low, mut high) = (0.05e5, 1.2e5);
        for _ in 0..50 {
            let p = 0.5 * (low + high);
            if make.at(p, ratio, rpm(n)).torque < torque {
                low = p
            } else {
                high = p
            }
        }
        make.at(low, ratio, rpm(n)).fuel * 1e3
    };
    b.target(&TARGETS, "c-idle", holds(&big, 0., 1., 800.));
    for (id, n, torque) in [
        ("c-exhaust-2000-light", 2000., 28.),
        ("c-exhaust-2000-full", 2000., 329.),
        ("c-exhaust-3000-full", 3000., 336.),
    ] {
        let near = |t: &&Test| t.burns() && (t.speed - rpm(n)).abs() < rpm(20.);
        let off = |t: &Test| (t.torque - torque).abs();
        let t = lv3
            .iter()
            .filter(near)
            .min_by(|a, b| off(a).total_cmp(&off(b)))
            .expect("the stand ran near this speed");
        let got = big.burning(t.fuel, t.ratio, t.p, t.speed).exhaust;
        let r = b.target(&TARGETS, id, got);
        if id.ends_with("full") {
            r.gap("late sparks at full load, which warm the exhaust, are left out");
        }
    }
    let boat = Make::outboard(&GAS);
    for n in [3000., 5000., 6000.] {
        let ratio = if n > 5500. { boat.rich } else { 1. };
        let torque = 86e3 * (n / 6000f64).powi(3) / rpm(n);
        let r = b.target(
            &TARGETS,
            &format!("c-boat-{n}"),
            holds(&boat, torque, ratio, n),
        );
        if n < 5500. {
            r.gap("before it planes a hull needs more than the cube of speed says");
        }
    }
    let curve = (4..30).map(|i| {
        let n = 200. * f64::from(i);
        [n, full(&big, 0.89e5, n)]
    });
    b.curve("full torque of the V6", ["rev/min", "N m"], curve);
}

/// Pa and K of the standard atmosphere up to 11 km.
fn standard(height: f64) -> Air {
    let t = 288.15 - 0.0065 * height;
    Air::earth(SEA * (t / 288.15).powf(5.2559), t, 0.)
}
/// Runs a motor at a speed that a stand holds, until it has settled.
fn held(make: &Make, air: Air, gas: f64, speed: f64) -> Made {
    let mut k = Motor::running(air);
    let pedal = Pedal {
        gas,
        on: true,
        starter: false,
    };
    (0..2 * ticks(5.))
        .map(|_| k.step(make, pedal, air, speed, tick() / 2.))
        .last()
        .expect("it runs for at least two steps")
}

fn petrol_altitude(b: &mut Bench) {
    let make = Make::v6(&GAS);
    let at = |feet: f64| held(&make, standard(feet * 0.3048), 1., rpm(1700.)).torque;
    let sea = at(0.);
    for (feet, share) in [(4000., 0.872), (8000., 0.757), (12_000., 0.662)] {
        b.near(
            &format!("power at {feet} ft over that at sea level"),
            "1",
            at(feet) / sea,
            share,
            0.03,
        );
    }
}

fn petrol_running(b: &mut Bench) {
    let make = Make::v6(&GAS);
    let day = Air::earth(98.7e3, 294., 0.);
    let dt = tick() / 2.;
    let go = |k: &mut Motor, w: &mut f64, pedal: Pedal, load: f64, seconds: f64| {
        let mut fuel = 0.;
        for _ in 0..2 * ticks(seconds) {
            // What it turns pulls less when it stands.
            *w = k.turn(&make, *w, |w| load * (w / 5.).clamp(-1., 1.), dt);
            fuel += k.step(&make, pedal, day, *w, dt).fuel * dt;
        }
        fuel / seconds
    };
    let on = Pedal {
        on: true,
        ..Pedal::default()
    };
    // From cold, with 2 s of the starter.
    let (mut k, mut w) = (Motor::new(day), 0.);
    go(&mut k, &mut w, on, 0., 1.);
    b.within("without a starter it stays still", "rad/s", w, -1e-6..=1e-6)
        .must();
    go(
        &mut k,
        &mut w,
        Pedal {
            starter: true,
            ..on
        },
        0.,
        2.,
    );
    go(&mut k, &mut w, on, 0., 20.);
    b.near("cold idle", "rev/min", w / rpm(1.), 600., 30.)
        .must();
    let mut k = Motor::running(day);
    w = make.idle;
    go(&mut k, &mut w, on, 0., 20.);
    let fuel = go(&mut k, &mut w, on, 0., 5.);
    b.near(
        "fuel at warm idle, 552 to 600 rev/min",
        "g/s",
        fuel * 1e3,
        0.24,
        0.04,
    )
    .gap("the pumps and the generator on the belt are left out");
    // Gas in the seat, 25 N m of the converter.
    go(&mut k, &mut w, on, 25., 10.);
    b.near(
        "idle in gear, 25 N m on the crank",
        "rev/min",
        w / rpm(1.),
        600.,
        40.,
    )
    .must();
    let mut hard = k;
    let mut slow = w;
    go(&mut hard, &mut slow, on, 150., 3.);
    b.within(
        "150 N m at idle stall it",
        "rev/min",
        slow / rpm(1.),
        0.0..=10.,
    )
    .must();
    go(&mut k, &mut w, Pedal { gas: 1., ..on }, 0., 4.);
    b.near(
        "full throttle without a load stops at the limit",
        "rev/min",
        w / rpm(1.),
        5800.,
        80.,
    )
    .must();
    let brakes = held(&make, day, 0., rpm(3000.));
    b.near(
        "fuel where the car pushes a closed throttle",
        "g/s",
        brakes.fuel,
        0.,
        1e-9,
    )
    .must();
    b.within("torque there", "N m", brakes.torque, -70.0..=-45.);
    // Rolling starts it without the starter.
    let (mut k, mut w) = (Motor::running(day), rpm(900.));
    k.fires = false;
    k.pedal.on = false;
    go(&mut k, &mut w, on, 0., 5.);
    b.near(
        "it catches when somebody turns it",
        "rev/min",
        w / rpm(1.),
        600.,
        40.,
    )
    .must();
}

/// Unheated air from a nozzle without a bell, into still air.
fn shock_cells(b: &mut Bench) {
    // Pressure inside over outside, mean length of the first cells over the width
    // of the nozzle, and how far the last one that was seen lies.
    for (over, area, cell, last) in [
        (2.699, 1., 0.96, 5.56),
        (3.062, 1., 1.15, 7.96),
        (3.247, 1., 1.24, 8.37),
        (4.732, 1., 1.71, 12.42),
        (7.699, 1.176, 2.35, 17.4),
    ] {
        let nozzle = Nozzle { throat: 0.01, area };
        let feed = Feed::cold(28.96, 1.4, 293., over * SEA);
        let j = jet(nozzle, &feed, SEA);
        let p = Plume::of(&j, nozzle.throat_d(), feed.p, &feed.chamber);
        let f = p.flame(&feed.chamber, &LAB, 0., 0.232);
        let what =
            format!("length of a shock cell over the width, {over} times the outside pressure");
        b.near(&what, "1", f.cell / nozzle.exit_d(), cell, 0.1 * cell)
            .fitted();
        let what = format!("where the last cell is seen, over the width, {over} times");
        b.near(
            &what,
            "1",
            f.cell * CELLS / nozzle.exit_d(),
            last,
            0.2 * last,
        )
        .fitted();
    }
}

fn hot_walls(b: &mut Bench) {
    // MW/m2 into a cooled wall, at mixture 6 but for the last.
    let flux = |pc: f64, ratio: f64, d: f64, area: f64, wall: f64| {
        let gas = HYDROLOX.chamber(HYDROLOX.place(ratio, 1.), pc);
        let nozzle = Nozzle {
            throat: 0.25 * std::f64::consts::PI * d * d,
            area: 1000.,
        };
        let [h, still] = carries(nozzle, pc, &gas, area, wall);
        h * (still - wall) / 1e6
    };
    let big = flux(205e5, 6., 0.262, 1., 800.);
    b.near("into the throat of SSME, 205 bar", "MW/m2", big, 160., 32.);
    // The throat is a ring, 6.4 mm wide. Bartz knows only round ones.
    let ring = flux(41.4e5, 6., 0.0127, 1., 730.);
    b.near(
        "into the throat of a plug nozzle, 41 bar",
        "MW/m2",
        ring,
        54.,
        11.,
    )
    .gap("the heat law knows round throats only, and this one is a ring");
    let far = [
        (50., 1.984),
        (100., 1.101),
        (200., 0.59),
        (500., 0.24),
        (975., 0.122),
    ];
    let pairs = far.map(|(area, q)| [flux(146e5, 5.68, 0.0254, area, 600.), q]);
    let what = "mean error of heat into a bell at 50 to 975 times the throat, 146 bar";
    b.within(what, "%", mean_error(pairs), 0.0..=20.).fitted();

    // The main engine: its fuel keeps the wall cold down to its lowest throttle.
    let main = main_engine(&METHALOX);
    let run = |order: f64| {
        let mut k = Stand::new(main.clone(), small_tanks(main.feed));
        k.run(order, 6., |_, _| ());
        (cooling(&main, &k.engine, &METHANE_COOLS), k.engine)
    };
    let (full, low) = (run(1.), run(main.floor));
    b.within(
        "fuel out of the wall of the main engine at full thrust",
        "K",
        full.0.fuel,
        200.0..=900.,
    );
    b.within(
        "the same at its lowest throttle",
        "K",
        low.0.fuel,
        full.0.fuel..=900.,
    )
    .must();
    b.within(
        "it boils at its lowest throttle",
        "yes",
        f64::from(low.0.boils),
        0.0..=0.,
    )
    .must();
    let mut landing = Stand::new(landing_engine(&METHALOX), small_tanks(16e5));
    let mut curve = vec![];
    landing.run(1., 40., |s, k| curve.push([s, k.engine.skirt]));
    b.within(
        "skirt of the landing engine after 40 s",
        "K",
        landing.engine.skirt,
        1100.0..=1700.,
    );
    b.curve("skirt of the landing engine", ["s", "K"], curve);
}

/// The engines of the first ship.
fn makes(b: &mut Bench) {
    let main = main_engine(&METHALOX);
    let at = |share: f64, outside| sheet(&METHALOX, main.pc * share, 3.6, main.nozzle, outside);
    b.near(
        "impulse of the main engine in space",
        "s",
        at(1., 0.).thrust / at(1., 0.).flow / G0,
        364.,
        4.,
    )
    .must();
    b.near(
        "its nozzle runs full at the 39 % that land the ship on Earth",
        "yes",
        f64::from(at(0.39, SEA).attached),
        1.,
        0.,
    )
    .must();
}

/// A car on a level road that its rear wheels push.
struct Car {
    make: Make,
    gears: Gears,
    drive: Drive,
    /// kg, m² of drag, m.
    mass: f64,
    drag: f64,
    wheel: f64,
    /// N that the driven wheels can hold.
    grip: f64,
    speed: f64,
    step: f64,
}
impl Car {
    fn step(&mut self, lever: Lever, gas: f64) {
        let turns = self.speed / self.wheel;
        let day = Air::earth(SEA, 293., 0.);
        let (make, gears) = (&self.make, &self.gears);
        let pull = self
            .drive
            .step(make, gears, lever, gas, true, false, day, turns, self.step);
        let resists = 0.5 * 1.2 * self.drag * self.speed * self.speed.abs()
            + 0.01 * self.mass * G0 * (self.speed / 0.1).clamp(-1., 1.);
        // Settled in the slope of the pull.
        let soft = -pull.slope / (self.wheel * self.wheel) * self.step / self.mass;
        let push = pull.torque / self.wheel / (1. + soft);
        self.speed += (push.clamp(-self.grip, self.grip) - resists) * self.step / self.mass;
    }
    /// The pickup that was tested: 5.3 l, with a driver and the inertia of the
    /// wheels in its mass.
    fn tested() -> Self {
        let day = Air::earth(SEA, 293., 0.);
        let make = Make::petrol(&GAS, 5.328e-3, 8., 11., rpm(5800.));
        let mass = 2361. + 80. + 90.;
        Self {
            gears: Gears::six(make.limit),
            drive: Drive::running(&make, day),
            make,
            mass,
            drag: 1.25,
            wheel: 0.367,
            // What it did up to 30 mph with traction control.
            grip: 0.47 * mass * G0,
            speed: 0.,
            step: tick(),
        }
    }
}
/// A dry road without an end.
struct Street;
impl Ground for Street {
    fn sample(&self, _: f64, _: f64) -> Surface {
        Surface::default()
    }
}
impl Road for Street {}
/// What holds a pickup with four driven wheels back at a speed in mph: lbf, lbf
/// for each mph and for each mph². Two trucks of 3,875 to 4,250 lb.
const ROLLS: [[f64; 3]; 5] = [
    [10.13, 0.8842, 0.02799],
    [15.41, 1.1311, 0.02291],
    [17.08, 1.1626, 0.0211],
    [34.113, 0.349, 0.032945],
    [33.812, 0.38145, 0.032585],
];
/// The pickup of the game, all of it, on a road.
fn pickup_of_the_game(b: &mut Bench) {
    let mph = 0.447_04;
    let driven = |v: &mut Vehicle, throttle: f64| {
        let tyre = TyreKind::AllTerrain;
        let controls = Controls {
            throttle,
            tyre,
            ..Controls::default()
        };
        v.step(tick(), controls, &mut Street);
    };
    let mut v = Vehicle::spawn(0., 0., 0., &Street);
    (0..ticks(1.)).for_each(|_| driven(&mut v, 0.));
    let (mut speeds, mut gears, mut passed) = (vec![], vec![], [f64::NAN; 2]);
    for i in 1..ticks(60.) {
        driven(&mut v, 1.);
        let (s, now) = (f64::from(i) * tick(), v.speed() / mph);
        speeds.push([s, now]);
        gears.push([s, f64::from(v.power.drive.gear)]);
        for (at, over) in passed.iter_mut().zip([60., 99.]) {
            if at.is_nan() && now >= over {
                *at = s;
            }
        }
    }
    b.curve("standing start", ["s", "mph"], speeds);
    b.curve("gear in it", ["s", ""], gears);
    b.within("0 to 60 mph", "s", passed[0], 4.8..=6.1);
    // 308 hp, 2038 kg and a driver: 6.1 s to 60 mph and 16.8 s to 100 mph. Two
    // others need 7.1 and 7.9 s, so theirs is the best that one can expect.
    let rated =
        |hp: f64, kg: f64, s: f64, to: f64| hp * 745.7 * s / (0.5 * kg * (to * mph).powi(2));
    for (s, theirs, to) in [(passed[0], 6.1, 60.), (passed[1], 16.8, 100.)] {
        let what = format!("work that the rated power does by {to} mph over that of the motion");
        let real = rated(308., 2038. + 80., theirs, to);
        b.near(&what, "1", rated(285., v.mass(), s, to), real, 0.15 * real);
    }
    b.near(
        "top speed, held by the governor",
        "mph",
        v.speed() / mph,
        100.,
        1.,
    );

    v.power.drive.gear = 0;
    let mut held = vec![];
    while v.speed() > 21. * mph {
        let was = v.speed();
        driven(&mut v, 0.);
        // The wheels turn as fast as the truck goes.
        let heavy = v.mass() + 4. * SPIN_INERTIA / RADIUS.powi(2);
        held.push([v.speed() / mph, heavy * (was - v.speed()) / tick()]);
    }
    for at in [95., 60., 22.] {
        let one = |k: &[f64; 3]| (k[0] + k[1] * at + k[2] * at * at) * 4.448_22;
        let real = ROLLS.iter().map(one).sum::<f64>() / 5.;
        let got = held
            .iter()
            .find(|p| p[0] < at)
            .expect("it rolls until it is below 21 mph")[1];
        let what = format!("force that holds it back at {at} mph out of gear");
        b.near(&what, "N", got, real, 0.1 * real).fitted();
    }
    b.curve("rolling out", ["mph", "N"], held);
}
fn pickup(b: &mut Bench) {
    let day = Air::earth(SEA, 293., 0.);
    let mut car = Car::tested();
    let mph = 0.447_04;
    let (mut speeds, mut cranks, mut passed) = (vec![], vec![], vec![]);
    let (mut far, mut quarter) = (0., f64::NAN);
    for i in 1..ticks(25.) {
        let before = car.speed / mph;
        car.step(Lever::Drive, 1.);
        let s = f64::from(i) * tick();
        far += car.speed * tick();
        speeds.push([s, car.speed / mph]);
        cranks.push([s, car.drive.crank / rpm(1.)]);
        for v in [30., 60., 75.] {
            if before < v && car.speed / mph >= v {
                passed.push(s);
            }
        }
        if quarter.is_nan() && far > 402.3 {
            quarter = car.speed / mph;
        }
    }
    b.within(
        "0 to 30 mph, where the tyres are the limit",
        "s",
        passed[0],
        2.6..=3.1,
    )
    .fitted();
    b.near(
        "30 to 60 mph at full throttle",
        "s",
        passed[1] - passed[0],
        4.2,
        0.4,
    );
    b.near(
        "30 to 75 mph at full throttle",
        "s",
        passed[2] - passed[0],
        7.65,
        0.7,
    );
    b.near("speed after a quarter of a mile", "mph", quarter, 92.8, 2.);
    b.curve("standing start", ["s", "mph"], speeds);
    b.curve("crank in a standing start", ["s", "rev/min"], cranks);

    for _ in 0..ticks(60.) {
        let gas = 0.3 + 0.2 * (70. * mph - car.speed);
        car.step(Lever::Drive, gas.clamp(0.01, 1.));
    }
    b.near(
        "crank at a steady 70 mph",
        "rev/min",
        car.drive.crank / rpm(1.),
        1750.,
        50.,
    );
    let per = car.drive.made.fuel / 0.745 / car.speed * 1e5;
    b.within("fuel there", "l/100 km", per, 8.0..=12.);
    // Foot off: the wheels turn the engine, and no fuel flows.
    let from = car.speed;
    (0..ticks(5.)).for_each(|_| car.step(Lever::Drive, 0.));
    b.within(
        "fuel while it rolls out",
        "g/s",
        car.drive.made.fuel * 1e3,
        0.0..=0.,
    )
    .must();
    b.within("it slows by", "m/s2", (from - car.speed) / 5., 0.3..=0.8);

    // The gearbox test: first gear, wheels held.
    let make = Make::v6(&GAS);
    let gears = Gears::six(make.limit);
    let mut held = Drive::running(&make, day);
    for _ in 0..ticks(60.) {
        held.step(
            &make,
            &gears,
            Lever::Drive,
            0.,
            true,
            false,
            day,
            0.,
            tick(),
        );
    }
    b.near(
        "4.3 L at idle in first gear",
        "rev/min",
        held.crank / rpm(1.),
        586.,
        30.,
    );
    b.near(
        "fuel at idle in first gear",
        "g/s",
        held.made.fuel * 1e3,
        0.259,
        0.04,
    );
    // Neither a cold engine nor thin air keeps it from starting.
    let high = Air::earth(6e4, 253., 0.);
    let mut cold = Drive::new(high);
    b.within(
        "it rests while it is off",
        "yes",
        f64::from(cold.rests()),
        1.0..=1.,
    )
    .must();
    let mut pull = Pull::default();
    for i in 0..ticks(10.) {
        let lever = if i < ticks(3.) {
            Lever::Neutral
        } else {
            Lever::Drive
        };
        pull = cold.step(&make, &gears, lever, 0., true, false, high, 0., tick());
    }
    let what = "started at -20 °C and 4300 m, it creeps with";
    b.within(what, "N m", pull.torque, 200.0..=1000.).must();
}

/// Milliseconds of one round, the mean of 60 and the best of 20 such means.
fn clock(mut round: impl FnMut()) -> f64 {
    let sixty = |round: &mut dyn FnMut()| {
        let clock = std::time::Instant::now();
        (0..60).for_each(|_| round());
        clock.elapsed().as_secs_f64() * 1e3 / 60.
    };
    (0..20).map(|_| sixty(&mut round)).fold(f64::MAX, f64::min)
}
fn cost(b: &mut Bench) {
    let build = || {
        let clock = std::time::Instant::now();
        std::hint::black_box(Table::pair(&GAS, METHANE, OXYGEN));
        clock.elapsed().as_secs_f64() * 1e3
    };
    let best = (0..5).map(|_| build()).fold(f64::MAX, f64::min);
    b.target(&TARGETS, "b-table-build", best);

    let main = main_engine(&METHALOX);
    let tank = |of: Fluid, t, kg, p| Tank::new(of, t, kg, 1.05, p);
    let mut k = Stand::new(
        main.clone(),
        [
            tank(Fluid::oxygen(), 95., 8e4, main.feed),
            tank(Fluid::methane(), 112., 2.5e4, main.feed),
        ],
    );
    k.run(1., 4., |_, _| ());
    let mut turn = 0u32;
    let one = clock(|| {
        turn += 1;
        k.run(0.9 + 0.1 * f64::from(turn % 2), tick() * 1.01, |_, _| ());
    });
    b.target(&TARGETS, "cost-engine", one * 1e3);

    let (landing, jets) = (landing_engine(&METHALOX), turning_jet(&METHALOX));
    let high = landing.feed;
    let mounts = [
        (&main, 4, [0, 1]),
        (&landing, 8, [2, 3]),
        (&jets, 16, [2, 3]),
    ];
    let mounts = mounts.into_iter().flat_map(|(design, count, from)| {
        let design = Arc::new(design.clone());
        (0..count).map(move |_| Mount {
            design: design.clone(),
            at: [0., -3., 0.],
            way: [0., -1., 0.],
            leans: 0.1,
            from,
        })
    });
    let tanks = [
        tank(Fluid::oxygen(), 95., 8e4, main.feed),
        tank(Fluid::methane(), 112., 2.5e4, main.feed),
        tank(Fluid::oxygen(), 95., 5e3, high),
        tank(Fluid::methane(), 112., 2e3, high),
    ];
    let craft = Craft {
        mounts: mounts.collect(),
        tanks: tanks.map(|k| (k, [0.; 3])).into(),
        dry: (15.5e3, [0.; 3]),
        up: [0., 1., 0.],
    };
    let mut place = Graph::new(Time(0));
    let ports = Ports::new(&mut place);
    let slot = place.edit(&ports.bodies).enter(vec![Body::default()]);
    let ship = engines(&mut place, &ports, "ship", slot, craft);
    let mut count = 0;
    let mut go = |place: &mut Graph, n: i64| {
        count += n;
        place.advance_to(Time(0).ticks(count));
    };
    let still = clock(|| go(&mut place, 1));
    place
        .edit(&ship.orders)
        .iter_mut()
        .for_each(|o| o.throttle = 1.);
    go(&mut place, 120);
    let all = clock(|| go(&mut place, 1));
    b.target(&TARGETS, "cost-ship", all);
    b.within("the same with every engine off", "ms", still, 0.0..=0.01);

    let day = Air::earth(SEA, 288., 0.);
    let plume = place
        .look(&ship.blasts)
        .last(ship.slot)
        .expect("the ship has engines")[0]
        .plume;
    let blast = Blast {
        from: Location::default().translated([0., 5., 0.]),
        way: [0., -1., 0.],
        plume,
    };
    let cells: Vec<Location> = (0..1000)
        .map(|i| {
            let [x, z] = [i % 32, i / 32].map(|v| (f64::from(v) - 15.5) * 0.56);
            Location::default().translated([x, 0., z])
        })
        .collect();
    let ground = clock(|| {
        let reach = Reach::new(&blast, 5., &day, 1e-3, 0.05);
        let load = |at: &Location| {
            let load = reach.at(*at, [0., 1., 0.]);
            load.p + load.drags()
        };
        let sum: f64 = cells.iter().map(load).sum();
        std::hint::black_box(sum);
    });
    b.target(&TARGETS, "cost-ground", ground)
        .gap("took 0.12 ms on a busy machine, 0.03 of it once per jet");

    let make = Make::v6(&GAS);
    let mut motor = Motor::running(day);
    let mut turn = 0u32;
    let crank = clock(|| {
        turn += 1;
        let speed = 200. + f64::from(turn % 100);
        let pedal = Pedal {
            gas: 0.5,
            on: true,
            starter: false,
        };
        std::hint::black_box(motor.step(&make, pedal, day, speed, tick()));
        std::hint::black_box(motor.turn(&make, speed, |w| 0.5 * w, tick()));
    });
    b.target(&TARGETS, "cost-cylinders", crank * 1e3);
}

/// Targets in `expected.json` that no rig reads, and why.
#[cfg(test)]
const LEFT_OUT: [&str; 2] = [
    // Chugging instability is not modelled.
    "l-chug-a", "l-chug-b",
];
#[test]
fn every_target_is_read() {
    let here = include_str!("burn.rs");
    let has = |text: String| here.contains(&text);
    // Whole, or put together from a front and an end.
    let named = |id: &&str| {
        let (front, end) = id.rsplit_once('-').unwrap_or((id, ""));
        has(format!("\"{id}\""))
            || has(format!("\"{front}-{{"))
            || has(format!("\"{front}\"")) && has(format!("}}-{end}\""))
    };
    let missing: Vec<_> = TARGETS.ids().filter(|id| !named(id)).collect();
    assert!(missing.is_empty(), "{missing:?}");
    assert!(LEFT_OUT.iter().all(|id| TARGETS.ids().any(|t| t == *id)));
}
