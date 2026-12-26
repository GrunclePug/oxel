//! Wheels that turn in water, half under and all the way down.
//!
//! The wheel hangs from a carriage that holds its height, its travel and its
//! turning. Papers are rebuilt with the law of the water alone, in a [`Flume`] with
//! cells of a fifth of the wheel. What gets into the air is read in a closed tank
//! of the whole engine.
use crate::{Bench, Rig, flume::Flume, hand::drive_with, tick, ticks};
use oxel_ground::{CELL, Column, Domain, Location, Medium};
use oxel_hydro::{self as water, WaterDomain, WheelMemory, bubble};
use oxel_vehicle::{TyreKind, Vehicle, rigid};
use std::f64::consts::{PI, TAU};

pub const RIGS: &[Rig] = &[
    Rig::new(
        "submerged/jeep-on-its-tyres",
        "Ehrlich and Nuttall 1969, Davidson Laboratory SIT-DL-69-1419 (AD0699422), fig. 16 to 19, pull of a floating M151 against rpm",
        jeep_on_its_tyres,
    ),
    Rig::new(
        "submerged/jeep-that-swims",
        "Ford tests quoted by Ehrlich and Nuttall 1969 (AD0699422), hull drag from there",
        jeep_that_swims,
    ),
    Rig::new(
        "submerged/drums",
        "Theodorsen and Regier 1944, NACA TR 793, eq. 19 and 21, drums in still fluid",
        drums,
    ),
    Rig::new(
        "submerged/taped-tread",
        "Rymiszewski 1963, ATAC 8088 (AD0608552), fig. 12, 1:8 model of the XM453 with bare and taped tyres",
        taped_tread,
    ),
    Rig::new(
        "submerged/lugs-of-all-shapes",
        "No measurement but the taped tyre: ribs along the tyre hold no water, bars across it hold the most",
        lugs_of_all_shapes,
    ),
    Rig::new(
        "submerged/nothing-flies-from-below",
        "No measurement: a wheel under water throws nothing into the air, and one that comes up does so step by step",
        nothing_flies_from_below,
    ),
    Rig::new(
        "submerged/bubbles-that-rise",
        "Wu and Gharib 1998, patt-sol/9804002, rise of single bubbles in clean water at 24.5 °C, read off the figure; Davies and Taylor 1950 for caps",
        bubbles_that_rise,
    ),
    Rig::new(
        "submerged/plume",
        "Fischer and others 1979, table 9.2, speed and width of a steady plume",
        plume,
    ),
    Rig::new(
        "submerged/holes-under-a-wheel",
        "Ndoye and others, Wheel Erosion Test, HR Wallingford 1107, depth of the hole after 20 min, read off the figure",
        holes_under_a_wheel,
    ),
    Rig::new(
        "submerged/lake-mud",
        "USGS OFR 2008-1340, table 2, erosion of 51 cores of Capitol Lake",
        lake_mud,
    ),
];

/// Lugs of one height with what they turn against the water, m² for each m² of
/// tread, and the share of open grooves.
#[derive(Clone, Copy, Default)]
struct Lugs {
    height: f64,
    front: f64,
    void: f64,
}
impl Lugs {
    /// Bars across the tyre that lean by `lean` radians, one every `pitch` metres
    /// and half of that wide. At a right angle they are ribs along it.
    fn bars(height: f64, pitch: f64, lean: f64) -> Self {
        Self {
            height,
            front: height / pitch * lean.cos(),
            void: 0.5,
        }
    }
    fn of(tyre: TyreKind) -> Self {
        let (height, void) = tyre.tread();
        let truck = Vehicle {
            tyre,
            ..Vehicle::default()
        };
        Self {
            height,
            front: truck.tread(0).front(),
            void,
        }
    }
}

/// A wheel in a tank. Metres, and metres per second.
#[derive(Clone, Copy)]
struct Wheel {
    radius: f64,
    width: f64,
    lugs: Lugs,
    /// Depth of the axle under the level of the water.
    under: f64,
    /// Speed of the rim and of the axle.
    rim: f64,
    travel: f64,
    /// 1 under the arch of a car, 0 alone.
    arch: f64,
}
/// What the carriage reads, as means.
#[derive(Clone, Copy, Debug, Default)]
struct Read {
    /// Push along the travel, N.
    thrust: f64,
    /// That the motor gives, N m.
    torque: f64,
}

struct Tank(Flume);
impl WaterDomain for Tank {
    fn water_cell(&mut self, x: f64, z: f64) -> Option<(&mut water::Column, f64)> {
        let cell = self.0.cell;
        let inside = |v: f64, n: usize| v >= 0. && v < n as f64 * cell;
        (inside(x, self.0.size[0]) && inside(z, self.0.size[1])).then(|| {
            let i = self.0.index([x, z]);
            (&mut self.0.columns[i], cell * cell)
        })
    }
    fn water_lattice(&self) -> Option<[f64; 3]> {
        Some([0.5 * self.0.cell, 0.5 * self.0.cell, self.0.cell])
    }
}

impl Wheel {
    fn at(&self, position: [f64; 3], dt: f64) -> water::Immersion {
        water::Immersion {
            wheel: Some(0),
            position,
            velocity: [0., 0., self.travel],
            axle: [1., 0., 0.],
            forward: [0., 0., 1.],
            up: [0., 1., 0.],
            omega: self.rim / self.radius,
            radius: self.radius,
            width: self.width,
            lug_height: self.lugs.height,
            void_fraction: self.lugs.void,
            lug_front: self.lugs.front,
            arch: self.arch,
            dt,
            ..water::Immersion::default()
        }
    }
    /// Turn in a tank 14 radii wide and 8 deep, for as long as the rim takes for
    /// 20 radii, and read the second half.
    fn run(&self) -> Read {
        self.run_for(20. * self.radius / self.rim, 160)
    }
    fn run_for(&self, time: f64, steps: u32) -> Read {
        let r = self.radius;
        let long = 14. * r + self.travel * time;
        let deep = 8. * r;
        let mut tank = Tank(Flume::new(r / 2.5, [14. * r, long], |_| [0., deep]));
        let mut memory = WheelMemory::default();
        let dt = time / f64::from(steps);
        let mut sum = Read::default();
        for i in 0..steps {
            for c in &mut tank.0.columns {
                c.begin_contact();
            }
            let along = 7. * r + self.travel * dt * (f64::from(i) + 0.5);
            let q = self.at([7. * r, deep - self.under, along], dt);
            let j = water::immerse(q, &mut memory, &mut tank);
            if 2 * i >= steps {
                sum.thrust += j.impulse[2] * 2. / time;
                sum.torque -= j.moment[0] * 2. / time;
            }
            tank.0.run(dt);
        }
        sum
    }
    /// What the turning adds to the push of a wheel that moves on at `travel`.
    fn pushes(&self, travel: f64) -> f64 {
        let on = Self { travel, ..*self };
        let held = Self { rim: 0., ..on };
        on.run().thrust - held.run_for(20. * self.radius / self.rim, 160).thrust
    }
    /// The speed at which `wheels` of these push as hard as `drag` N s²/m² holds
    /// back, which is the drag of the wheels too.
    fn swims(&self, wheels: f64, drag: f64) -> f64 {
        let (mut low, mut high) = (0., 0.5 * self.rim);
        for _ in 0..10 {
            let travel = 0.5 * (low + high);
            if wheels * self.pushes(travel) > drag * travel * travel {
                low = travel;
            } else {
                high = travel;
            }
        }
        0.5 * (low + high)
    }
}

/// The tyre of the jeep, 7.50-16. Bars 12/32 of an inch high are what sellers
/// give for this tread. How far apart they are, about 67 mm, is our estimate.
const JEEP: Wheel = Wheel {
    radius: 0.385,
    width: 0.2,
    lugs: Lugs {
        height: 0.0095,
        front: 0.12,
        void: 0.4,
    },
    under: 0.41,
    rim: 10.,
    travel: 0.,
    arch: 1.,
};

/// A jeep held in a raft turns its wheels. The pull of four or of the two at the
/// back, over the number of wheels, the density, the square of the turns per second
/// and the fourth power of the diameter.
fn jeep_on_its_tyres(bench: &mut Bench) {
    let pull = |under: f64, rpm: f64| {
        let turns = rpm / 60.;
        let wheel = Wheel {
            under,
            rim: TAU * turns * JEEP.radius,
            ..JEEP
        };
        wheel.run().thrust / (1000. * turns * turns * (2. * JEEP.radius).powi(4))
    };
    // From the lowest to the highest of the drives, with and without skirts.
    for (under, low, high) in [
        (0.30, 0.018, 0.023),
        (0.41, 0.012, 0.026),
        (0.51, 0.019, 0.027),
    ] {
        bench
            .within(
                &format!("pull with the axle {under} m deep, 255 rpm"),
                "1",
                pull(under, 255.),
                low..=high,
            )
            .fitted();
    }
    bench.within(
        "pull at 109 rpm over that at 288 rpm, axle 0.30 m deep",
        "1",
        pull(0.30, 109.) / pull(0.30, 288.),
        0.9..=1.1,
    );
    // The law may not know how long its steps are, from 1 to 24 ms here.
    let steps = |n: u32| JEEP.run_for(20. * JEEP.radius / JEEP.rim, n).thrust;
    bench
        .near(
            "pull in steps of 24 ms over that in steps of 1 ms",
            "1",
            steps(32) / steps(768),
            1.,
            0.02,
        )
        .must();
    // Not measured but worked out from the engine and its gears, so an upper bound.
    // The fit of the report is 0.008123 rpm^1.834 in foot pounds, and single runs
    // lie up to 1.75 times apart. Losses in the gears and the bearings are in it.
    let rpm: f64 = 232.;
    let wheel = Wheel {
        under: 0.6,
        rim: TAU * rpm / 60. * JEEP.radius,
        ..JEEP
    };
    let report = 0.008123 * rpm.powf(1.834) * 1.356;
    bench.within(
        "torque over that of the report, fully under",
        "1",
        wheel.run().torque / report,
        0.57..=1.,
    );
}

/// The same jeep afloat at full throttle.
fn jeep_that_swims(bench: &mut Bench) {
    // 232 rpm with all four driven, table II. A drag coefficient of 0.8 on 1.05 m².
    let wheel = Wheel {
        under: 0.30,
        rim: TAU * 232. / 60. * JEEP.radius,
        ..JEEP
    };
    let speed = wheel.swims(4., 0.5 * 1000. * 0.8 * 1.05);
    // 2 to 2.2 mph.
    bench.near("speed on tyres alone", "m/s", speed, 0.94, 0.1);
}

fn drums(bench: &mut Bench) {
    // As a wheel far under, alone. The torque is πρω²a⁴L times the friction.
    let drum = |radius: f64, rim: f64, sand: f64| {
        let wheel = Wheel {
            radius,
            width: radius,
            // Sand as Lettau's grains: a front of one half and a height that gives
            // back the diameter.
            lugs: Lugs {
                height: sand / 7.5,
                front: 0.5,
                void: 0.,
            },
            under: 3. * radius,
            rim,
            travel: 0.,
            arch: 0.,
        };
        let read = wheel.run();
        let friction = read.torque / (PI * 1000. * rim * rim * radius.powi(3));
        (friction, read.thrust / read.torque * radius)
    };
    for (radius, rim, reynolds) in [(0.1, 1., 1e5), (0.44, 10., 4.4e6)] {
        let (got, thrust) = drum(radius, rim, 0.);
        let root = (0..30).fold(15., |x: f64, _| 4.07 * (reynolds / x).log10() - 0.6);
        bench
            .near(
                &format!("friction of a smooth drum, Reynolds number {reynolds:.0e}"),
                "1",
                got,
                root.powi(-2),
                0.05 * root.powi(-2),
            )
            .must();
        bench
            .within(
                "thrust of a drum alone in the deep",
                "1",
                thrust,
                -0.01..=0.01,
            )
            .must();
    }
    // Sand of a fiftieth of the radius.
    let measured = (2.12 + 4.07 * 50_f64.log10()).powi(-2);
    let (got, _) = drum(0.44, 10., 0.44 / 50.);
    bench
        .near(
            "friction of a drum under sand",
            "1",
            got,
            measured,
            0.05 * measured,
        )
        .must();
}

/// A model truck swims on eight tyres, and again with tape over their treads. The
/// drag of its hull follows from one run with treads.
fn taped_tread(bench: &mut Bench) {
    // A "shallow tread with transverse lugs". We take our all-terrain one at this
    // size, since the report gives no height.
    let tread = Lugs::of(TyreKind::AllTerrain);
    let model = Wheel {
        radius: 0.076,
        width: 0.054,
        lugs: Lugs {
            height: tread.height * 0.076 / rigid::RADIUS,
            ..tread
        },
        // Loaded, its tyres are about three quarters under.
        under: 0.04,
        rim: 1.,
        travel: 0.,
        arch: 1.,
    };
    let turning = |rpm: f64, lugs: Lugs| Wheel {
        rim: TAU * rpm / 60. * model.radius,
        lugs,
        ..model
    };
    let known = turning(174., model.lugs);
    let drag = 8. * known.pushes(0.213) / 0.213_f64.powi(2);
    for (rpm, bare, taped) in [(131., 0.162, 0.101), (295., 0.332, 0.201)] {
        let with = turning(rpm, model.lugs).swims(8., drag);
        bench.near(
            &format!("speed with treads, {rpm} rpm"),
            "m/s",
            with,
            bare,
            0.1 * bare,
        );
        let without = turning(rpm, Lugs::default()).swims(8., drag);
        bench.near(
            &format!("speed with tape over speed with treads, {rpm} rpm"),
            "1",
            without / with,
            taped / bare,
            0.05,
        );
    }
}

/// Thrust of the pickup's wheel with its top 20 cm under and 10 m/s at the rim.
fn lugs_of_all_shapes(bench: &mut Bench) {
    let push = |lugs: Lugs| {
        Wheel {
            radius: rigid::RADIUS,
            width: rigid::WIDTH,
            lugs,
            under: 0.64,
            rim: 10.,
            travel: 0.,
            arch: 1.,
        }
        .run()
        .thrust
    };
    let smooth = push(Lugs::default());
    let quarter = PI / 4.;
    let shapes = [
        ("ribs", 2. * quarter),
        ("chevrons", quarter),
        ("paddles", 0.),
    ];
    let mut last = [0.; 3];
    for height in [0.004, 0.01, 0.018, 0.028, 0.06] {
        let row = shapes.map(|(_, lean)| push(Lugs::bars(height, 0.12, lean)));
        for (k, (name, _)) in shapes.iter().enumerate() {
            if k > 0 {
                bench
                    .within(
                        &format!("{name} of {height} m against the next lower"),
                        "N",
                        row[k],
                        last[k]..=f64::INFINITY,
                    )
                    .must();
            }
        }
        bench
            .near(
                &format!("ribs of {height} m over a smooth tyre"),
                "1",
                row[0] / smooth,
                1.,
                0.05,
            )
            .must();
        last = row;
    }
    let tyres = [
        TyreKind::Highway,
        TyreKind::AllTerrain,
        TyreKind::Chains,
        TyreKind::OffRoad,
        TyreKind::Mud,
    ];
    let row = tyres.map(|t| push(Lugs::of(t)));
    bench.curve(
        "tyres",
        ["highway, all-terrain, chains, off-road, mud", "thrust N"],
        row.iter().enumerate().map(|(i, t)| [i as f64, *t]),
    );
    bench
        .within(
            "mud tyre over highway tyre",
            "1",
            row[4] / row[0],
            2. ..=f64::INFINITY,
        )
        .must();
}

/// Volume of water in the air over that of a wheel half out, and how much of it
/// was thrown each second, m³, by the depth of the axle.
fn nothing_flies_from_below(bench: &mut Bench) {
    let thrown = |under: f64, travel: f64| {
        let deep = 1.6;
        let mut world = Domain::new_box(
            move |_: [f64; 2]| Column {
                hardness: 1.,
                joints: 0.,
                water_level: Some(deep),
                ..Column::default()
            },
            [[-1.5, -1.5], [1.5, 1.5 + travel]],
        );
        let truck = Vehicle {
            tyre: TyreKind::OffRoad,
            ..Vehicle::default()
        };
        let lugs = Lugs::of(TyreKind::OffRoad);
        let omega = 14. / rigid::RADIUS;
        let (mut spin, mut z, mut sum) = (0., 0., 0.);
        for _ in 0..ticks(2. / 3.) {
            let place = Location::new(0.5 * CELL, 0., z);
            drive_with(&mut world, place, |road, origin, dt| {
                let at = place.relative_to(origin);
                let dt = dt / 4.;
                for k in 0..4 {
                    let along = at[2] + travel * dt * (f64::from(k) + 0.5);
                    let q = water::Immersion {
                        wheel: Some(0),
                        position: [at[0], deep - under, along],
                        velocity: [0., 0., travel],
                        axle: [1., 0., 0.],
                        forward: [0., 0., 1.],
                        up: [0., 1., 0.],
                        omega,
                        radius: rigid::RADIUS,
                        width: rigid::WIDTH,
                        lug_height: lugs.height,
                        void_fraction: lugs.void,
                        lug_front: lugs.front,
                        arch: 1.,
                        dt,
                        ..water::Immersion::default()
                    };
                    road.immerse_tread(q, truck.tread(0), spin);
                    spin += omega * dt;
                }
            });
            z += travel * tick();
            for p in world.particles().iter().filter(|p| p.water) {
                if f64::from(p.age_s) <= tick() * 1.001 {
                    let ball = 4. / 3. * PI * f64::from(p.radius).powi(3);
                    sum += ball / (2. / 3.);
                }
            }
        }
        sum
    };
    let whole = thrown(0., 0.);
    for (what, travel) in [("on the spot", 0.), ("at 4 m/s", 4.)] {
        let read = bench
            .within(
                &format!("thrown with the top 2 cm under, {what}"),
                "m3/s",
                thrown(rigid::RADIUS + 0.02, travel),
                // Waves may bare the top for a moment.
                0. ..=1e-6,
            )
            .must();
        // In so small a box they keep their height, and the water sinks by 2 cm.
        if travel == 0. {
            read.gap("known gap");
        }
    }
    let mut last = 0.;
    let mut curve = vec![];
    for out in [0.04, 0.08, 0.12, 0.16, 0.24] {
        let share = thrown(rigid::RADIUS - out, 0.) / whole;
        curve.push([out, share]);
        bench
            .within(
                &format!("{out} m out over half out, step from the last"),
                "1",
                share - last,
                0. ..=0.45,
            )
            .must();
        last = share;
    }
    bench.curve("share thrown", ["out m", "share"], curve);
}

fn bubbles_that_rise(bench: &mut Bench) {
    // The same bubble rises at two speeds there, by how gently it was let go. The
    // slow one, like a hard ball, is that of water which is not clean.
    for (mm, slow, fast) in [(1., 0.12, 0.28), (1.5, 0.15, 0.33), (2., 0.16, 0.27)] {
        bench.within(
            &format!("a bubble of {mm} mm"),
            "m/s",
            bubble::rise(1e-3 * mm),
            0.9 * slow..=1.1 * fast,
        );
    }
    for mm in [30., 50., 70.] {
        let cap = 0.707 * (9.81_f64 * 1e-3 * mm).sqrt();
        bench.near(
            &format!("a cap of {mm} mm"),
            "m/s",
            bubble::rise(1e-3 * mm),
            cap,
            0.05 * cap,
        );
    }
    // Reynolds number 157 ± 10.
    let swings = (50..300)
        .map(|i| 1e-5 * f64::from(i))
        .find(|&d| bubble::swing(d)[1] > 0.)
        .expect("a bubble of 3 mm swings");
    bench.within(
        "Reynolds number of the smallest that swings",
        "1",
        bubble::rise(swings) * swings / 1e-6,
        147. ..=167.,
    );
    let sizes = (1..=60).map(|i| 1e-3 * f64::from(i));
    bench.curve(
        "rise",
        ["diameter m", "speed m/s"],
        sizes.map(|d| [d, bubble::rise(d)]),
    );
}

/// Air that leaves a hose on the floor of a closed tank for some seconds.
fn plume(bench: &mut Bench) {
    const DEEP: f64 = 5.;
    const AIR: f64 = 0.01;
    // Speed of the water in the middle and deviation of the cloud, both at a height.
    let blow = |step: f64, height: f64| {
        let mut world = Domain::new_box(
            |_: [f64; 2]| Column {
                hardness: 1.,
                joints: 0.,
                water_level: Some(DEEP),
                ..Column::default()
            },
            [[-3., -3.], [3., 3.]],
        );
        let (mut seen, mut lift, mut wide) = (0., 0., 0.);
        for i in 0..(8. / step) as usize {
            world.step_with(step, Location::ZERO, |ground, origin, dt| {
                let at = Location::ZERO.relative_to(origin);
                ground.breathe([at[0], 0.05, at[2]], [0.; 3], AIR * dt, 0.0088);
            });
            if f64::from(i as u32) * step < 5. {
                continue;
            }
            for p in world
                .particles()
                .iter()
                .filter(|p| p.within != Medium::Air && p.water)
            {
                if (p.position.local[1] - height).abs() < 0.25 {
                    let air = f64::from(p.radius).powi(3);
                    seen += air;
                    lift += air * (f64::from(p.pace[1]) - bubble::rise(f64::from(p.drop_diameter)));
                    wide += air * f64::from(p.scatter);
                }
            }
        }
        [lift / seen, wide / seen]
    };
    let buoyancy = 9.81 * AIR;
    for height in [1.5, 3.] {
        let [speed, _] = blow(tick(), height);
        // The mean over a cloud with the profile of the plume is half of its peak.
        let mean = 0.5 * 4.7 * (buoyancy / height).cbrt();
        bench.near(
            &format!("speed {height} m up"),
            "m/s",
            speed,
            mean,
            0.15 * mean,
        );
    }
    let [mid, wide] = blow(tick(), 3.);
    bench.near("deviation 3 m up", "m", wide, 0.076 * 3., 0.076);
    for (name, step) in [
        ("8 ms", 1. / 120.),
        ("33 ms", 1. / 30.),
        ("50 ms", 1. / 20.),
    ] {
        bench
            .near(
                &format!("speed in steps of {name} over that of the tick"),
                "1",
                blow(step, 3.)[0] / mid,
                1.,
                0.1,
            )
            .must();
    }
}

fn holes_under_a_wheel(bench: &mut Bench) {
    // Dug until the sand no longer moves.
    let hole = |rim: f64, gap: f64| {
        let still =
            |deep: f64| water::picked_up(water::speed_on_bed(rim, gap + deep, 0.05))[0] <= 0.;
        (0..2000)
            .map(|i| 1e-4 * f64::from(i))
            .find(|&d| still(d))
            .expect("no hole is 20 cm deep")
    };
    for (rim, gap, low, high) in [
        (0.31, 0.005, 0.003, 0.007),
        (0.47, 0.005, 0.019, 0.027),
        (0.62, 0.005, 0.038, 0.040),
        (0.78, 0.005, 0.056, 0.057),
        (0.47, 0.01, 0.019, 0.021),
        (0.62, 0.01, 0.032, 0.037),
        (0.78, 0.01, 0.049, 0.051),
        (0.47, 0.02, 0.013, 0.015),
        (0.62, 0.02, 0.028, 0.030),
        (0.78, 0.02, 0.044, 0.046),
    ] {
        let read = bench.within(
            &format!("hole at {rim} m/s, {} mm above the sand", 1000. * gap),
            "m",
            hole(rim, gap),
            low - 0.005..=high + 0.005,
        );
        if gap == 0.01 {
            read.fitted();
        }
    }
}

fn lake_mud(bench: &mut Bench) {
    // The mean and one standard deviation of each of the two numbers.
    for stress in [1_f64, 3., 10.] {
        let speed = (stress / (water::BED_DRAG_CF * 1000.)).sqrt();
        let [low, high] =
            [(0.78, 0.001), (0.18, 0.0147)].map(|(from, rate)| rate * (stress / from - 1.));
        bench
            .within(
                &format!("mud lifted at {stress} Pa"),
                "kg/m2/s",
                water::picked_up(speed)[1],
                low..=high,
            )
            .fitted();
    }
}
