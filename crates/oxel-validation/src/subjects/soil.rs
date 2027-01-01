use super::skin;
use crate::{
    Bench, Rig,
    plate::{self, DIRT, SAND},
    tick, ticks,
    wheel::{self, Wheel},
};
use oxel_ground::{Brush, Column, Domain, Location, Material, Tool, TyreKind};
use oxel_soil::matter::coating::pull_off_soil_pa;
use oxel_soil::{Layer, Load, Profile, plough::Grip};

pub const RIGS: &[Rig] = &[
    Rig::new(
        "soil/plate-on-tilled-loam",
        "Rashidi, Fakhri, Sheikhi, Azadeh and Razavi 2012, Middle-East J. Sci. Res. 12, 1364, table 6, https://www.idosi.org/mejsr/mejsr12(10)12/9.pdf",
        plate_on_tilled_loam,
    ),
    Rig::new(
        "soil/shear-of-silty-sand-damp-and-flooded",
        "Pauly 2019, thesis, Colorado State University, tables 4.5 and 4.6, https://mountainscholar.org/bitstream/10217/197382/1/Pauly_colostate_0053N_15611.pdf",
        shear_of_silty_sand,
    ),
    Rig::new(
        "soil/pressed-in-a-ring",
        "Tang, Cui, Eslami and Défossez 2009, tables 1 and 2, https://arxiv.org/abs/0812.4938",
        pressed_in_a_ring,
    ),
    Rig::new(
        "soil/poured-heaps",
        "Microscopic mechanism of the angle of repose in friable loess 2022, Front. Earth Sci. 9, 777467, https://www.frontiersin.org/articles/10.3389/feart.2021.777467",
        poured_heaps,
    ),
    Rig::new(
        "soil/wet-slope-loose-and-dense",
        "Iverson and others 2000, Science 290, 513, table 1 and text, https://doi.org/10.1126/science.290.5491.513",
        wet_slope,
    ),
    Rig::new(
        "soil/ripping-tine",
        "Ndisya, Gitau, Mbuge and Hiuhu 2016, Agric. Eng. Int. 18(4), 52, figure 15, https://cigrjournal.org/index.php/Ejounral/article/view/3865",
        ripping_tine,
    ),
    Rig::new(
        "soil/adhesion",
        "Yuan et al. 2025, tables 1-2 and fig. 6 (normal pull-off stress of rubber on four cohesive soils)",
        adhesion,
    ),
];

/// A plate of 0.30 by 0.15 m on sandy loam, ploughed, harrowed and levelled two
/// weeks before: 1460 kg/m³ and 6 % of water. The table gives one curve. Five
/// smaller plates of one area differed by 16 % in stiffness.
fn plate_on_tilled_loam(bench: &mut Bench) {
    const DENSITY: f64 = 1460.;
    let bed = plate::bed(
        DIRT,
        plate::compaction(DIRT, DENSITY),
        plate::moisture(DENSITY, 0.06),
    );
    let table = [
        (0.017, 109.),
        (0.029, 153.),
        (0.049, 240.),
        (0.078, 349.),
        (0.104, 436.),
    ];
    let mut curve = vec![];
    for (depth, kpa) in table {
        let got = plate::pressure(&bed, 0.15, depth) / 1000.;
        curve.push([depth, got]);
        let reading = bench.near(
            &format!("pressure at {} mm", (1000. * depth).round()),
            "kPa",
            got,
            kpa,
            0.16 * kpa,
        );
        // A fifth too soft far down.
        if depth > 0.05 {
            reading.gap("plates read one table of another loam, whatever the density");
        }
    }
    bench.curve("plate", ["sinkage m", "pressure kPa"], curve);
}

/// Loose silty sand, 13.8 kN/m³ dry, with a quarter of its pores full and with
/// all of them full, in a direct shear box at 18 to 49 kPa. The lowest and the
/// highest pair of cohesion and friction give the range.
fn shear_of_silty_sand(bench: &mut Bench) {
    const NORMAL: f64 = 33.4;
    for (name, moisture, low, high, why) in [
        (
            "a quarter full",
            0.25,
            (5.96, 30.5_f64),
            (8.14, 33.6_f64),
            "the table holds dry sand of 28 degrees, and silt adds no cohesion",
        ),
        (
            "flooded",
            1.,
            (1.84, 34.9),
            (3.38, 35.6),
            "flooded sand takes the plate values of a wet clay",
        ),
    ] {
        let bed = plate::bed(SAND, 0., moisture);
        let line = |(c, phi): (f64, f64)| c + NORMAL * phi.to_radians().tan();
        bench
            .within(
                &format!("shear stress under {NORMAL} kPa, pores {name}"),
                "kPa",
                plate::shear(&bed, 1000. * NORMAL, 0.06) / 1000.,
                line(low)..=line(high),
            )
            .gap(why);
    }
}

/// Sieved sandy loam in a ring of 70 mm, loaded in steps to 800 kPa and unloaded.
/// From 1050 and 1030 kg/m³ it went to 1410 and 1380, from 1220 and 1230 to 1420
/// and 1480, from 1330 and 1290 to 1450. So the end hardly depends on the start.
/// It had 0.08 kg of organic carbon per kg. The engine's loose dirt has 1410.
fn pressed_in_a_ring(bench: &mut Bench) {
    let mut bed = plate::bed(DIRT, 0., 0.35);
    let load = Load {
        pressure: 800e3,
        width: 5.,
        length: 5.,
        dt: 300.,
        ..Load::default()
    };
    bed.press(load, 1.);
    let dense = bed.density();
    let packing = "loam has one loose and one packed density, both without humus";
    bench
        .near(
            "shortening of the loosest bed",
            "1",
            1. - plate::loose(DIRT) / dense,
            0.255,
            0.02,
        )
        .gap(packing);
    bench
        .within("density after 800 kPa", "kg/m³", dense, 1380. ..=1480.)
        .gap(packing);
}

/// Dry grains poured from a fixed funnel. Most heaps of angular gravel stood at
/// 32 to 34°, of coarse sand at 34 to 36° and of sandy loess at 36 to 38°. Their
/// heaps were 0.2 m wide and ours are 2 m. The angle of a heap does not depend on
/// its size when it is large against the grain.
fn poured_heaps(bench: &mut Bench) {
    let floor = |_: [f64; 2]| Column::default();
    for (name, material, range) in [
        ("gravel", Material::Gravel, 32. ..=34.),
        ("sand", Material::Sand, 34. ..=36.),
        ("loess", Material::Dirt, 36. ..=38.),
    ] {
        let mut world = Domain::new_box(floor, [[-1.7; 2], [1.7; 2]]);
        let funnel = Brush {
            tool: Tool::PourSoil,
            material,
            radius: 0.15,
            strength: 0.4,
            moisture: 0.,
        };
        for i in 0..ticks(26.) {
            if i < ticks(25.) {
                world.brush(Location::ZERO, funnel, tick());
            }
            world.step_empty(tick(), Location::ZERO);
        }
        let flank: Vec<_> = (0..85)
            .map(|i| 0.02 * f64::from(i))
            .map(|r| [r, world.sample(Location::new(r, 0., 0.)).height])
            .collect();
        let top = flank[0][1];
        let at = |share: f64| {
            flank
                .iter()
                .find(|p| p[1] < share * top)
                .map_or(0., |p| p[0])
        };
        let slope = 0.6 * top / (at(0.2) - at(0.8));
        let reading = bench.within(
            &format!("slope of a heap of {name}"),
            "°",
            slope.atan().to_degrees(),
            range,
        );
        // Our sand is the one of Lube and others.
        reading.gap(match material {
            Material::Gravel => "dry gravel rests at one slope of 38 degrees, whatever its stones",
            Material::Sand => "our sand is another one, whose heaps stood at 30 degrees",
            _ => "0.05 degrees too steep, and the size of cells and ticks moves it more",
        });
        bench.curve(name, ["radius m", "height m"], flank);
    }
}

/// Loamy sand, 65 cm deep and 2 m wide on concrete at 31°, held by a wall at its
/// foot and wetted until it slid. Loose, with half its volume pores, it sped up to
/// more than 1 m/s within a second. Dense, with 0.41, it crept in bouts of less
/// than 0.3 m and below 0.1 m/s.
fn wet_slope(bench: &mut Bench) {
    const FALL: f64 = 0.600860619;
    let slope = |compaction: f64, moisture: f64, water: f64| {
        move |[x, _]: [f64; 2]| {
            let bed = -x * FALL;
            let soil = if (0. ..4.6).contains(&x) { 0.65 } else { 0. };
            Column {
                // The wall at the foot is as high as the soil. Beyond it is a pit.
                height: if (4.6..4.9).contains(&x) {
                    bed + 0.65
                } else if x > 4.9 {
                    bed - 2.
                } else {
                    bed + soil
                },
                soil: [0., 0.89, 0.06, 0.05].map(|s| s * soil),
                compaction,
                moisture,
                water_level: (water > 0. && soil > 0.).then_some(bed + water),
                ..Column::default()
            }
        }
    };
    // The walls are smooth, so a narrow strip does.
    let corners = [[0., -0.14], [6., 0.14]];
    let middle = Location::new(2.3, 0., 0.);
    let along = |world: &Domain| world.sample(middle).transport[0] / 31_f64.to_radians().cos();
    // Way in m and greatest speed in m/s of the surface in some seconds.
    let slide = |world: &mut Domain, seconds: f64| {
        let start = along(world);
        let (mut last, mut speed) = (start, 0_f64);
        for _ in 0..(seconds * 10.) as usize {
            for _ in 0..ticks(0.1) {
                world.step_empty(tick(), Location::ZERO);
            }
            let now = along(world);
            speed = speed.max((now - last) / (f64::from(ticks(0.1)) * tick()));
            last = now;
        }
        (last - start, speed)
    };
    let mut loose = Domain::new_box(slope(0., 1., 0.), corners);
    bench.within(
        "loose and wet, speed after a second",
        "m/s",
        slide(&mut loose, 1.).1,
        1. ..=4.,
    );
    let mut dense = Domain::new_box(slope(1., 1., 0.), corners);
    bench.within(
        "dense and wet, greatest speed",
        "m/s",
        slide(&mut dense, 3.).1,
        0. ..=0.1,
    );
    // Rested first, then rained on, as in the experiment. It takes minutes, so
    // most of the water is there from the start.
    let rained_on = |rain: f64| {
        let mut soaked = Domain::new_box(slope(0., 0.98, 0.05), corners);
        let (crept, _) = slide(&mut soaked, 5.);
        let rain = Brush {
            tool: Tool::PourWater,
            radius: 5.,
            strength: 1e-3 * rain / 3600.,
            ..Brush::default()
        };
        let (mut speed, mut minutes) = (0_f64, 0.);
        while speed < 1. && minutes < 5. {
            soaked.brush(middle, rain, 1.);
            speed = speed.max(slide(&mut soaked, 1.).1);
            minutes += 1. / 60.;
        }
        [crept, minutes, speed.max(slide(&mut soaked, 1.).1)]
    };
    // Whether the skin runs all the way or stops halfway hangs on the last drop. One rain
    // said 1.77 m/s and one 5 % harder 0.72. So it is the middle one of five.
    let mut runs: Vec<_> = std::thread::scope(|s| {
        let runs = [80., 90., 100., 110., 120.].map(|rain| s.spawn(move || rained_on(rain)));
        runs.into_iter()
            .map(|run| run.join().expect("no rain panicked"))
            .collect()
    });
    runs.sort_by(|a, b| a[2].total_cmp(&b[2]));
    let [crept, _, speed] = runs[2];
    bench.within("loose and damp, way in 5 s", "m", crept, 0. ..=0.02);
    // It starts at the foot and eats its way up as a skin of a few centimetres that
    // runs at 1 to 2 m/s. The mean over the whole depth lies at the lower end of that.
    bench.within(
        "loose and rained on from rest, greatest speed, middle of five rains",
        "m/s",
        speed,
        1. ..=4.,
    );
    bench.curve(
        "rain until it slides",
        ["minutes", "speed m/s"],
        runs.iter().map(|[_, minutes, speed]| [*minutes, *speed]),
    );
}

/// A tine 5 cm wide pulled at 0.83 m/s through sandy clay of 1530 kg/m³ dry and
/// 19 % water. Force over width, four runs each, read off a figure within
/// 0.07 kN/cm. How thick the tine was is not told, 2 cm here.
fn ripping_tine(bench: &mut Bench) {
    const DENSITY: f64 = 1530.;
    let bed = plate::bed(
        DIRT,
        plate::compaction(DIRT, DENSITY),
        plate::moisture(DENSITY, 0.19),
    );
    let strata = Profile::new(Layer {
        soil: bed.soil.map(|d| 100. * d),
        ..bed
    })
    .strata();
    for (depth, rake, force) in [
        (25, 45, 0.70),
        (40, 30, 1.75),
        (40, 45, 1.42),
        (40, 75, 2.40),
    ] {
        let deep = 0.01 * f64::from(depth);
        let long = 1.2 * deep / f64::from(rake).to_radians().sin();
        let tine = skin::blade(0.05, long, 0.02, rake.into(), deep, 0.03);
        let mut bank = skin::Bank::new(move |depth| strata.at(depth), Grip::rough(0.6));
        let draft = -skin::driven(&mut bank, tine, [0.83, 0., 0., 0., 0., 0.])[0];
        bench
            .near(
                &format!("draft per width, {depth} cm deep, rake {rake}°"),
                "kN/cm",
                draft / 5000.,
                force,
                0.15,
            )
            .gap("our loam is weaker than their sandy clay, while the tine law holds");
    }
}

/// Rubber pulled off four soils, and what of them a wheel of the pickup takes along
/// through its coat. The four pull-off points are the calibration knots of `pull_off_soil_pa`
/// itself, checked to keep the table and lookup honest.
fn adhesion(bench: &mut Bench) {
    // Share of clay, plastic and liquid limit, and the wetness at which most of it
    // sticks, all over the dry mass. Then that greatest stress in kPa.
    for (clay, plastic, liquid, water, kpa) in [
        (0.1587, 0.1961, 0.2904, 0.3005, 18.24),
        (0.3181, 0.2521, 0.3537, 0.3524, 23.49),
        (0.3679, 0.2433, 0.3695, 0.3756, 26.41),
        (0.4952, 0.2258, 0.4148, 0.4069, 34.49),
    ] {
        let soil = format!("soil with {:.0} % of clay", 100. * clay);
        bench
            .within(
                &format!("pull-off from dry {soil}"),
                "Pa",
                pull_off_soil_pa(clay, plastic, liquid, 0.),
                0. ..=0.,
            )
            .must();
        bench
            .near(
                &format!("greatest pull-off from {soil}"),
                "kPa",
                pull_off_soil_pa(clay, plastic, liquid, water) / 1e3,
                kpa,
                0.1 * kpa,
            )
            .fitted();
    }
    // A hundredth more water halves it.
    bench
        .near(
            "pull-off from the last soil, too wet",
            "kPa",
            pull_off_soil_pa(0.4952, 0.2258, 0.4148, 0.4178) / 1e3,
            17.8,
            0.15 * 17.8,
        )
        .fitted();

    // Dry soil in kg on the coated tyre after 3 m at 2 m/s, and after 4.5 m more at 15 m/s.
    let drum = oxel_ground::coat::shapes::Mesh::drum(0.44, 0.34, 0.04);
    let surface = std::sync::Arc::new(oxel_ground::coat::Surface::new(
        &drum.corners,
        &drum.triangles,
        0.04,
    ));
    let coats = |soil: [f64; 4], moisture: f64| {
        let bed = wheel::bed(0.3, soil, 0., moisture);
        let mut wheel = Wheel::new(bed, 8., TyreKind::default(), 4500.);
        let mut worn = oxel_ground::Worn::new(oxel_ground::coat::Coat::new(
            surface.clone(),
            oxel_ground::coat::Base::RUBBER,
        ));
        let dt: f64 = 1. / 60.;
        [(1.5, 2.), (0.3, 15.)].map(|(seconds, speed)| {
            let steps = (seconds / dt).round() as usize;
            for _ in 0..steps {
                wheel.drive(dt, speed, speed);
                let w = wheel.world.pose().wheels[0];
                wheel.world.wear(&mut worn, w.position, w.orientation, dt);
            }
            let by = worn.coat.by_stuff();
            by[0] + by[1] + by[2] + by[3]
        })
    };
    let [mud, spun] = coats([0., 0., 0.25, 0.75], 0.85);
    let [sand, _] = coats([0., 1., 0., 0.], 0.01);
    // Nobody weighed these. The ranges say what anybody sees on a tyre.
    bench
        .within(
            "damp mud on a tyre after 3 m",
            "kg",
            mud,
            0.05..=f64::INFINITY,
        )
        .assumed();
    bench
        .within("dry sand on it over mud", "1", sand / mud, 0. ..=0.2)
        .assumed();
    bench
        .within("mud left on it at 15 m/s", "1", spun / mud, 0. ..=0.8)
        .assumed();
}
