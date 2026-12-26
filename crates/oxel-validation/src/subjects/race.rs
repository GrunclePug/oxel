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
use oxel_whitewater::{Block, Race, Spinner};
use std::f64::consts::TAU;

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
        .gap("known gap");
    // A cell is a third of the radius, so the readings blur over a fifth of the
    // race near its edge.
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
        let blurs = "known gap";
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
    // The blades are blurred over three cells, which is more than their radius. The
    // vortices from their tips are thinner still, and where they break
    // up they would tear the jet apart, so here it holds together for too long.
    let thin = "known gap";
    bench
        .within(
            "fastest water behind the disc over n D sqrt(CT)",
            "",
            got[0] / unit,
            1.57..=1.72,
        )
        .gap(thin);
    bench
        .within("its radius", "R", got[1], 0.59..=0.68)
        .gap(thin);
    bench
        .within(
            "fastest swirl over the fastest speed aft",
            "",
            got[2] / got[0],
            0.57..=1.,
        )
        .gap(thin);
    bench
        .within("speed left after 1 D", "", got[3] / got[0], 0.83..=0.88)
        .gap(thin);
    bench
        .within("speed left after 2 D", "", got[4] / got[0], 0.65..=0.8)
        .gap(thin);
    bench
        .within("speed left after 3 D", "", got[5] / got[0], 0.46..=0.53)
        .gap(thin);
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
