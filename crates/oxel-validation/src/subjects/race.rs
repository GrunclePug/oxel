//! The water behind turning blades against lasers in tanks, and the bookkeeping
//! of `oxel-whitewater`. The blades are those of `oxel-boat`, whose loads have
//! rigs of their own. What the three-dimensional water does not know yet:
//! hulls as solid bodies in it, and vortices thinner than a cell.
use super::boat::vp1304;
use crate::{Bench, Rig};
use oxel_boat::{
    prop::{Inflow, Load, Propeller, wageningen},
    race::settled,
};
use oxel_hydro::{
    Column as WaterColumn, Entry, Immersion, Sheet, SplashDomain, Spray, WATER_DENSITY,
    WaterDomain, WheelMemory, immerse, part_water,
};
use oxel_boat::whitewater::{Block, Race, Spinner, leap::Thrown};
use std::{collections::HashMap, f64::consts::TAU};

pub const RIGS: &[Rig] = &[
    Rig::new(
        "race/behind-a-propeller",
        "SVA Potsdam 3754 (2011), LDV behind VP1304, pages 3.28 to 3.45, https://www.sva-potsdam.de/wp-content/uploads/2016/03/SVA-report-3754.pdf",
        behind,
    ),
    Rig::new(
        "race/jet-of-a-resting-propeller",
        "Hamill, Kee and Ryan 2015, table 3, propeller 1, Proc. ICE Maritime Engineering 168, 62; decay after Hamill 1987, Stewart 1992 and Lam 2011 in Jiang et al. 2020, table A1, https://www.mdpi.com/2077-1312/8/12/1025",
        jet,
    ),
    Rig::new(
        "race/any-step",
        "the step length may not change the race",
        steps,
    ),
    Rig::new(
        "race/books",
        "what goes in comes out, and still water costs nothing",
        books,
    ),
    Rig::new(
        "race/thrown-water-energy",
        "Conservation of energy: thrown water never carries away more energy than the mechanical work put into the water",
        thrown_water_energy,
    ),
];

const DEEP: f64 = 50.;

/// A tank with one propeller whose shaft lies along x, `deep` diameters under
/// the surface. Its diameter is five and a half cells, as behind the boat.
struct Tank {
    water: Block,
    blades: Spinner,
    diameter: f64,
    rate: f64,
    time: f64,
    until: f64,
}
impl Tank {
    fn new(prop: &Propeller, rate: f64, along: f64) -> (Self, Load) {
        let (blades, load) = settled(
            prop,
            rate * TAU,
            &Inflow {
                along,
                depth: DEEP,
                ..Inflow::default()
            },
        );
        let d = prop.diameter;
        let blades = Spinner {
            axis: [1., 0., 0.],
            hub: [0., -1.45 * d, 0.],
            velocity: [along, 0., 0.],
            ..blades
        };
        (
            Self {
                water: Block::new(d / 5.5, 16),
                blades,
                diameter: d,
                rate,
                time: 0.,
                until: 0.,
            },
            load,
        )
    }
    /// Lets it turn, in ticks of `dt` seconds.
    fn run(&mut self, turns: f64, dt: f64) {
        self.until += turns / self.rate;
        while self.time < self.until - 0.5 * dt {
            let blades = &self.blades;
            self.water
                .advance(dt, |b, from, to| blades.lay(b, from * dt, to * dt));
            self.water.tend(dt, &|_, _| true);
            self.blades.turn += self.blades.spin * dt;
            self.blades.hub[0] += self.blades.velocity[0] * dt;
            self.time += dt;
        }
    }
    /// Mean speed on a circle `x` diameters behind the disc and `r` radii from
    /// the shaft: aft, and with the turning.
    fn ring(&self, x: f64, r: f64) -> [f64; 2] {
        const PLACES: usize = 48;
        let hub = self.blades.hub;
        let r = 0.5 * r * self.diameter;
        let mut sum = [0.; 2];
        for i in 0..PLACES {
            let (sin, cos) = (TAU * i as f64 / PLACES as f64).sin_cos();
            let v = self.water.velocity([
                hub[0] - x * self.diameter,
                hub[1] + r * cos,
                hub[2] + r * sin,
            ]);
            // A turn about the shaft goes from up to the side.
            let round = (v[2] * cos - v[1] * sin) * self.blades.spin.signum();
            sum = [sum[0] - v[0], sum[1] + round];
        }
        sum.map(|s| s / PLACES as f64)
    }
    /// The fastest ring at a distance, m/s, and its radius over that of the
    /// propeller, for one of the two speeds.
    fn peak(&self, x: f64, which: usize) -> [f64; 2] {
        let rings = (0..=24)
            .map(|i| 0.05 * f64::from(i))
            .map(|r| [self.ring(x, r)[which], r]);
        rings.fold(
            [0.; 2],
            |best, now| if now[0] > best[0] { now } else { best },
        )
    }
    /// The same as a mean over the last part of the run.
    fn mean<const N: usize>(
        &mut self,
        turns: f64,
        dt: f64,
        read: impl Fn(&Self) -> [f64; N],
    ) -> [f64; N] {
        const TIMES: usize = 12;
        let mut sum = [0.; N];
        for _ in 0..TIMES {
            self.run(turns / TIMES as f64, dt);
            sum.iter_mut()
                .zip(read(self))
                .for_each(|(s, v)| *s += v / TIMES as f64);
        }
        sum
    }
}

fn behind(bench: &mut Bench) {
    let (speed, rate) = (7.204, 23.);
    let prop = vp1304();
    let (mut tank, load) = Tank::new(&prop, rate, speed);
    let dt = 0.125 / rate;
    tank.run(5., dt);
    let radii = [0.5, 0.7, 0.9, 1.05];
    let got = tank.mean(1.5, dt, |t| {
        std::array::from_fn::<_, 8, _>(|i| t.ring(0.2, radii[i / 2])[i % 2] / speed)
    });
    // The propeller of the boat's crate pushes a little less or more than the
    // one in the tunnel, and the race follows from that.
    let push = load.thrust / (0.25 * 1000. * rate * rate * prop.diameter.powi(4));
    bench
        .within(
            "thrust of the blades over the measured one",
            "",
            push,
            0.9..=1.1,
        )
        .gap("the blade law is fitted to flatter blades, these push 14 % too hard");
    let blurs = "a cell of a third of the radius blurs the edge of the race";
    for (i, (aft, round)) in [
        (0.193, 0.159),
        (0.237, 0.148),
        (0.211, 0.074),
        (-0.012, -0.039),
    ]
    .into_iter()
    .enumerate()
    {
        let r = radii[i];
        let reading = bench.near(
            &format!("speed added aft at {r} R over the headway"),
            "",
            got[2 * i],
            aft,
            0.05,
        );
        if r >= 0.7 {
            reading.gap(blurs);
        }
        let reading = bench.near(
            &format!("speed added round at {r} R over the headway"),
            "",
            got[2 * i + 1],
            round,
            0.05,
        );
        if r == 1.05 {
            reading.gap(blurs);
        }
    }
    bench.curve(
        "speed aft at 0.2 D",
        ["r/R", "over the headway"],
        (0..=14).map(|i| {
            [
                0.1 * f64::from(i),
                tank.ring(0.2, 0.1 * f64::from(i))[0] / speed,
            ]
        }),
    );
}

/// Three blades of 76 mm at 1000 a minute, as in table 3 of Hamill.
fn resting() -> (Tank, Load, f64) {
    let rate = 1000. / 60.;
    let (tank, load) = Tank::new(&wageningen(0.076, 3, 0.47, 1.), rate, 0.);
    let unit =
        rate * tank.diameter * (load.thrust / (1000. * rate * rate * tank.diameter.powi(4))).sqrt();
    (tank, load, unit)
}

fn jet(bench: &mut Bench) {
    let (mut tank, load, unit) = resting();
    let dt = 1. / 240.;
    tank.run(22., dt);
    let got = tank.mean(8., dt, |t| {
        // The blades themselves are blurred over a cell and a half each way.
        let (near, round) = (t.peak(0.15, 0), t.peak(0.15, 1));
        [
            near[0],
            near[1],
            round[0],
            t.peak(1., 0)[0],
            t.peak(2., 0)[0],
            t.peak(3., 0)[0],
        ]
    });
    let coefficient = load.thrust / (1000. * tank.rate.powi(2) * tank.diameter.powi(4));
    bench.near("thrust number of the blades", "", coefficient, 0.402, 0.05);
    let wide = "the blades are blurred over three cells, more than their radius";
    let calm = "vortices of the tips are too blurred to tear the jet apart";
    bench
        .within(
            "fastest water behind the disc over n D sqrt(CT)",
            "",
            got[0] / unit,
            1.57..=1.72,
        )
        .gap(wide);
    bench
        .within("its radius", "R", got[1], 0.59..=0.68)
        .gap(wide);
    bench
        .within(
            "fastest swirl over the fastest speed aft",
            "",
            got[2] / got[0],
            0.57..=1.,
        )
        .gap(wide);
    bench
        .within("speed left after 1 D", "", got[3] / got[0], 0.83..=0.88)
        .gap(calm);
    bench
        .within("speed left after 2 D", "", got[4] / got[0], 0.65..=0.8)
        .gap(calm);
    bench
        .within("speed left after 3 D", "", got[5] / got[0], 0.46..=0.53)
        .gap(calm);
    bench.curve(
        "fastest water",
        ["x/D", "m/s"],
        (1..=12).map(|i| [0.5 * f64::from(i), tank.peak(0.5 * f64::from(i), 0)[0]]),
    );
}

/// The same jet in ticks from 1/480 to 1/30 s. Water crosses a cell of it in
/// 1/200 s, the water behind the boat one in 1/90 s.
fn steps(bench: &mut Bench) {
    let read = |ticks: f64| {
        let (mut tank, _, unit) = resting();
        tank.run(15., 1. / ticks);
        let got = tank.mean(8., 1. / ticks, |t| [t.peak(1., 0)[0], t.peak(2., 0)[0]]);
        (got.map(|v| v / unit), tank.water.books.pushed[0])
    };
    let (fine, pushed) = read(480.);
    for ticks in [120., 60., 30.] {
        let (got, push) = read(ticks);
        for (i, x) in [1, 2].into_iter().enumerate() {
            bench
                .near(
                    &format!(
                        "fastest water after {x} D in ticks of 1/{ticks} s over that of 1/480 s"
                    ),
                    "",
                    got[i] / fine[i],
                    1.,
                    0.1,
                )
                .must();
        }
        bench
            .near(
                &format!("impulse of the blades in ticks of 1/{ticks} s over that of 1/480 s"),
                "",
                push / pushed,
                1.,
                0.01,
            )
            .must();
    }
}

/// One propeller of the boat runs for a second near the surface and stops.
fn books(bench: &mut Bench) {
    let speed = 6.;
    let (blades, _) = settled(
        &wageningen(0.387, 3, 0.65, 1.1),
        25. * TAU,
        &Inflow {
            along: speed,
            depth: DEEP,
            ..Inflow::default()
        },
    );
    let mut blades = Spinner {
        hub: [0., -0.25, 0.],
        velocity: [0., 0., speed],
        ..blades
    };
    let mut race = Race::new(0.07);
    let dt = 1. / 60.;
    let gas = 0.1 * dt;
    let mut over = [0.; 4];
    let mut take = |race: &mut Race| {
        for o in race.take_over() {
            for (sum, part) in over.iter_mut().zip([
                o.impulse[0],
                o.impulse[1],
                o.impulse[2],
                o.air[0] + o.air[1],
            ]) {
                *sum += part;
            }
        }
        over
    };
    for _ in 0..60 {
        race.advance(dt, &[[blades.hub[0], blades.hub[2]]], |b, from, to| {
            blades.lay(b, from * dt, to * dt);
            let at = |t: f64| [0., blades.hub[1], blades.hub[2] + (speed * t * dt) - 0.1];
            b.vent(at(from), at(to), 0.05, 0, gas * (to - from));
        });
        blades.turn += blades.spin * dt;
        blades.hub[2] += speed * dt;
        take(&mut race);
    }
    let left = take(&mut race);
    let books = race.water.books;
    bench
        .near(
            "impulse aft in the water and handed on, over what the blades gave",
            "",
            (race.water.impulse()[2] + left[2]) / books.pushed[2],
            1.,
            0.01,
        )
        .must();
    let air: f64 = race.water.air().iter().sum();
    bench
        .near(
            "air in the water, risen and handed on, over what went in",
            "",
            (air + books.surfaced + left[3]) / (books.blown + books.torn),
            1.,
            0.02,
        )
        .must();
    let mut seconds = 0.;
    while !race.rests() && seconds < 60. {
        race.advance(dt, &[], |_, _, _| ());
        seconds += dt;
    }
    bench
        .within(
            "time until nothing is left to compute",
            "s",
            seconds,
            1. ..=4.,
        )
        .must();
}

const GRAVITY: f64 = 9.81;

fn leap_energy(thrown: &[Thrown]) -> f64 {
    thrown
        .iter()
        .map(|t| {
            let v2: f64 = t.velocity.iter().map(|v| v * v).sum();
            WATER_DENSITY * t.volume * (0.5 * v2 + GRAVITY * t.high.max(0.))
        })
        .sum()
}

/// Boat propeller thrusting aft and slightly upward in 0.5 m shallow water (boat aground).
/// Returns `(thrown_energy_j, work_in_j)` over 2.5 s.
fn boat_aground_energy(cell: f64, rate: u32) -> (f64, f64) {
    let spin = 28. * TAU;
    let (blades, load) = settled(
        &wageningen(0.387, 3, 0.65, 1.1),
        spin,
        &Inflow {
            along: 0.,
            depth: 0.25,
            ..Inflow::default()
        },
    );
    // Kicked-up leg aground throws wash aft and upward through the surface.
    let tilt = 25_f64.to_radians();
    let (s, c) = tilt.sin_cos();
    let mut blades = Spinner {
        hub: [0., -0.25, 0.],
        velocity: [0.; 3],
        axis: [0., -s, c],
        up: [0., c, s],
        ..blades
    };
    let mut race = Race::new(cell);
    let dt = 1. / f64::from(rate);
    let duration = 2.5;
    let steps = (duration * f64::from(rate)).round() as usize;
    let mut thrown_j = 0.;
    for _ in 0..steps {
        race.water.wake(0., 0., 0.5);
        race.water.dig(&|_, _| 0.5);
        race.advance(dt, &[[0., 0.]], |b, from, to| {
            blades.lay(b, from * dt, to * dt);
        });
        blades.turn += blades.spin * dt;
        thrown_j += leap_energy(&race.take_thrown());
    }
    let shaft_j = load.torque.abs() * spin * duration;
    (thrown_j, shaft_j)
}

/// Flat-bed water grid with configurable cell spacing for wheel-in-a-ford checks.
struct FordPool {
    cell: f64,
    depth: f64,
    cells: HashMap<(i64, i64), WaterColumn>,
    thrown_j: f64,
}
impl FordPool {
    fn new(cell: f64, depth: f64) -> Self {
        Self {
            cell,
            depth,
            cells: HashMap::new(),
            thrown_j: 0.,
        }
    }
    fn record(&mut self, s: &Spray) {
        let v2: f64 = s.velocity.iter().map(|v| v * v).sum();
        let rise = (s.position[1] - self.depth).max(0.);
        self.thrown_j += WATER_DENSITY * s.volume * (0.5 * v2 + GRAVITY * rise);
    }
}
impl WaterDomain for FordPool {
    fn water_cell(&mut self, x: f64, z: f64) -> Option<(&mut WaterColumn, f64)> {
        let ix = (x / self.cell).floor() as i64;
        let iz = (z / self.cell).floor() as i64;
        let depth = self.depth;
        let col = self.cells.entry((ix, iz)).or_insert_with(|| {
            let mut c = WaterColumn::default();
            c.water.depth = depth;
            c
        });
        Some((col, self.cell * self.cell))
    }
    fn water_lattice(&self) -> Option<[f64; 3]> {
        Some([0.5 * self.cell, 0.5 * self.cell, self.cell])
    }
    fn eject(&mut self, drop: Spray) -> bool {
        self.record(&drop);
        true
    }
}
impl SplashDomain for FordPool {
    fn launch(&mut self, water: Spray, _sheet: Sheet) {
        self.record(&water);
    }
}

/// Pickup tyre rolling at 10 m/s through an 18 cm ford for 0.6 s.
/// Returns `(thrown_energy_j, work_in_j)`.
fn wheel_ford_energy(cell: f64, rate: u32) -> (f64, f64) {
    let depth = 0.18;
    let speed = 10.;
    let radius = 0.44;
    let omega = speed / radius;
    let dt = 1. / f64::from(rate);
    let steps = (0.6 * f64::from(rate)).round() as usize;
    let mut pool = FordPool::new(cell, depth);
    let mut memory = WheelMemory::default();
    let mut work_j = 0.;
    for k in 0..steps {
        let z = speed * k as f64 * dt;
        let q = Immersion {
            wheel: Some(0),
            position: [0., radius, z],
            velocity: [0., 0., speed],
            axle: [1., 0., 0.],
            up: [0., 1., 0.],
            forward: [0., 0., 1.],
            dt,
            omega,
            radius,
            width: 0.34,
            lug_height: 0.025,
            void_fraction: 0.6,
            ..Immersion::default()
        };
        let mut r = immerse(q, &mut memory, &mut pool);
        part_water(&q, &mut memory, &mut pool, &mut r);
        let drag_work = -(r.impulse[0] * q.velocity[0]
            + r.impulse[1] * q.velocity[1]
            + r.impulse[2] * q.velocity[2]);
        let spin_work = -(r.moment[0] * q.omega);
        work_j += (drag_work + spin_work).max(0.);
    }
    (pool.thrown_j, work_j)
}

/// A 0.6 m crate (250 kg) dropped from 3.5 m into 0.6 m shallow water.
/// Returns `(race_thrown_j, race_work_j, entry_thrown_j, entry_work_j)`.
fn falling_crate_energy(cell: f64, rate: u32) -> (f64, f64, f64, f64) {
    let side = 0.6_f64;
    let area = side * side;
    let mass = 250.0_f64;
    let depth = 0.6_f64;
    let cd = 1.05_f64;
    let dt = 1. / f64::from(rate);
    let mut race = Race::new(cell);
    let mut entry = Entry::default();
    // Start at the instant the bottom touches the water surface after a 3.5 m free fall.
    let mut bottom_y = 0.0_f64;
    let mut vy = -(2. * GRAVITY * 3.5).sqrt();
    let mut race_thrown_j = 0.;
    let mut race_work_j = 0.;
    let mut entry_thrown_j = 0.;
    let mut entry_work_j = 0.;

    let steps = (0.8 * f64::from(rate)).round() as usize;
    for _ in 0..steps {
        let sunk = (-bottom_y).clamp(0., side);
        let wet = sunk / side;
        let drag = if vy < 0. && wet > 0. {
            0.5 * WATER_DENSITY * cd * area * vy * vy
        } else {
            0.
        };
        let buoy = WATER_DENSITY * area * sunk * GRAVITY;
        let broken = entry.go([0., vy, 0.], [area, area], wet, drag, GRAVITY, dt);
        entry_thrown_j += 0.5 * WATER_DENSITY * broken.thrown * broken.speed * broken.speed;
        entry_work_j += drag * (-vy).max(0.) * dt;

        // Displace water radially outward and slightly upward around the crate rim while plunging.
        let impulse_total = drag * dt / WATER_DENSITY;
        let center_y = (bottom_y + 0.5 * sunk).clamp(-depth + 0.05, -0.05);
        race.water.wake(0., 0., 0.8);
        race.water.dig(&|_, _| depth);
        race.advance(dt, &[[0., 0.]], |b, from, to| {
            if impulse_total <= 0. {
                return;
            }
            let frac = to - from;
            const RING: usize = 16;
            for i in 0..RING {
                let a = TAU * i as f64 / RING as f64;
                let (s, c) = a.sin_cos();
                let at = [0.22 * c, center_y, 0.22 * s];
                // Equal-and-opposite downward + displaced outward/upward rim surge.
                let each = impulse_total * frac / RING as f64;
                let push = [0.4 * each * c, 0.65 * each, 0.4 * each * s];
                let before = b.velocity(at);
                b.push(&[(at, push)]);
                let after = b.velocity(at);
                race_work_j += WATER_DENSITY
                    * (0..3)
                        .map(|k| 0.5 * push[k] * (before[k] + after[k]))
                        .sum::<f64>();
            }
        });
        race_thrown_j += leap_energy(&race.take_thrown());

        // Advance crate until it rests on the shallow bed.
        let acc = (buoy + drag) / mass - GRAVITY;
        vy = (vy + acc * dt).min(0.);
        bottom_y += vy * dt;
        if bottom_y <= -depth {
            bottom_y = -depth;
            vy = 0.;
        }
    }
    (race_thrown_j, race_work_j, entry_thrown_j, entry_work_j)
}

/// Thrown water energy must never exceed the mechanical work put into the water,
/// for a boat, a wheel in a ford and a falling crate, across two cell sizes and two steps.
fn thrown_water_energy(bench: &mut Bench) {
    use rayon::prelude::*;

    // 1. Boat propeller aground in shallow water (oxel-whitewater/leap.rs).
    let boat_cases = [(0.07, 30_u32), (0.07, 120), (0.10, 30), (0.10, 120)];
    let boat_out: Vec<_> = boat_cases
        .into_par_iter()
        .map(|(cell, rate)| (cell, rate, boat_aground_energy(cell, rate)))
        .collect();
    for (cell, rate, (out, work)) in boat_out {
        let ratio = if work > 0. { out / work } else { f64::NAN };
        bench
            .within(
                &format!(
                    "boat aground: thrown water energy over shaft work (cell {cell} m, 1/{rate} s)"
                ),
                "1",
                ratio,
                1e-4..=1.,
            )
            .must();
    }

    // 2. Wheel wading through a shallow ford (oxel-hydro immerse + part_water).
    let wheel_cases = [(0.07, 30_u32), (0.07, 120), (0.14, 30), (0.14, 120)];
    let wheel_out: Vec<_> = wheel_cases
        .into_par_iter()
        .map(|(cell, rate)| (cell, rate, wheel_ford_energy(cell, rate)))
        .collect();
    for (cell, rate, (out, work)) in wheel_out {
        let ratio = if work > 0. { out / work } else { f64::NAN };
        bench
            .within(
                &format!(
                    "wheel in ford: thrown water energy over drag work (cell {cell} m, 1/{rate} s)"
                ),
                "1",
                ratio,
                1e-4..=1.,
            )
            .must();
    }

    // 3. Falling crate plunging into shallow water (oxel-whitewater Race + oxel-hydro Entry).
    let crate_cases = [(0.07, 30_u32), (0.07, 120), (0.10, 30), (0.10, 120)];
    let crate_out: Vec<_> = crate_cases
        .into_par_iter()
        .map(|(cell, rate)| (cell, rate, falling_crate_energy(cell, rate)))
        .collect();
    for (cell, rate, (race_out, race_work, entry_out, entry_work)) in crate_out {
        let race_ratio = if race_work > 0. {
            race_out / race_work
        } else {
            f64::NAN
        };
        bench
            .within(
                &format!(
                    "falling crate (race): thrown water energy over work put in (cell {cell} m, 1/{rate} s)"
                ),
                "1",
                race_ratio,
                1e-4..=1.,
            )
            .must();
        if cell == 0.07 {
            let entry_ratio = if entry_work > 0. {
                entry_out / entry_work
            } else {
                f64::NAN
            };
            bench
                .within(
                    &format!(
                        "falling crate (entry): thrown water energy over drag work (1/{rate} s)"
                    ),
                    "1",
                    entry_ratio,
                    1e-4..=1.,
                )
                .must();
        }
    }
}
