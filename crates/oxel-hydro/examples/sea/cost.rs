//! What the sea costs, on one core. Run it alone:
//! `cargo run --release -p oxel-hydro --example sea_cost`
use oxel_hydro::flow::{Alone, CELLS, Flow, Place, SIDE, Water};
use oxel_hydro::sea::airy::{self, Wave};
use oxel_hydro::sea::far::{Places, Window};
use oxel_hydro::sea::rim::{self, Rim};
use oxel_systems::Time;
use std::hint::black_box;
use std::time::Instant;

/// The shortest time that it takes, s.
fn best(times: u32, mut work: impl FnMut()) -> f64 {
    let once = |work: &mut dyn FnMut()| {
        let from = Instant::now();
        work();
        from.elapsed().as_secs_f64()
    };
    (0..times).map(|_| once(&mut work)).fold(f64::MAX, f64::min)
}

/// A storm of 4 m and 12 s on a beach of one in fifty, seen by a player at the
/// water's edge: cells of 2.24 m from 10 m of water on, and finer ones near.
struct Beach {
    water: Flow,
    rim: Rim,
    sea: Places,
}
const CELL: f64 = 0.56;
/// Width of the finest cells, m, and the corners of each size in chunks of it.
const SIZES: [(u8, [[i128; 2]; 2]); 3] = [
    (2, [[0, 0], [16, 12]]),
    (1, [[24, 8], [32, 16]]),
    (0, [[56, 20], [60, 28]]),
];
fn bed(x: f64) -> f64 {
    -10. + x / 50.
}
impl Beach {
    fn new() -> Self {
        // Waves that cells of this size can carry. Shorter ones are only drawn.
        let carried = |w: &Wave| {
            let k = airy::number(w.omega, 10.);
            k * 10. < 2.9 && std::f64::consts::TAU / k > 8. * 4. * CELL
        };
        let waves: Vec<_> = airy::sea(4., 12., 3.3, 0.17, 20., 96, 11)
            .into_iter()
            .filter(carried)
            .collect();
        let window = Window::new([600, 1], [1., 10.], &waves, |x, _| bed(x));
        let (mut water, mut rim, mut led) = (Flow::new(CELL, Time(0)), Rim::default(), vec![]);
        water.waves = true;
        let band = rim::band(12., 10.);
        for (n, (level, [from, to])) in SIZES.into_iter().enumerate() {
            let (width, side) = (CELL * f64::from(1 << level), SIDE as i128);
            for key in (from[1]..to[1]).flat_map(|z| (from[0]..to[0]).map(move |x| [x, z])) {
                // Finer ones take the place of these.
                let finer = SIZES.get(n + 1).is_some_and(|(l, [from, to])| {
                    (0..2).all(|a| (from[a] >> (level - l)..to[a] >> (level - l)).contains(&key[a]))
                });
                if finer {
                    continue;
                }
                let place = Place { level, key };
                let at = |k: usize| {
                    [0, 1].map(|a| {
                        let cell = [k % SIDE, k / SIDE][a] as i128;
                        ((key[a] * side + cell) as f64 + 0.5) * width
                    })
                };
                let fill = |k: usize| {
                    let [x, z] = at(k);
                    let [level, u, w] = window.spot(x, z, 0.).at(0.);
                    let depth = (level - bed(x)).max(0.);
                    let speed = if depth > 0.05 { [u, w] } else { [0.; 2] };
                    Water {
                        bed: bed(x),
                        depth,
                        speed,
                        rough: 0.001,
                        dunes: 0.,
                    }
                };
                water.set(place, (0..CELLS).map(|k| (k, Some(fill(k)))));
                let long = SIZES[0].1[1].map(|n| (n * side) as f64 * 4. * CELL);
                let cells = (0..CELLS).filter_map(|k| {
                    let [x, z] = at(k);
                    let aside = [0.25 * band[0], 2. * band[1]];
                    let strong = [(x, band), (z, aside), (long[1] - z, aside)]
                        .map(|(to, band)| rim::strength(to, width, band));
                    let most = strong.into_iter().fold(0., f64::max);
                    (level == 2 && most > 0.).then_some((k, most))
                });
                let cells: Vec<_> = cells.collect();
                led.extend(cells.iter().map(|c| at(c.0)));
                rim.lead(place, cells);
            }
        }
        let sea = Places::new(&window, 0., led);
        Self { water, rim, sea }
    }
    /// Four ticks of water, and the seconds that they take.
    fn run(&mut self) -> f64 {
        let from = Instant::now();
        let to = self.water.now().ticks(4);
        self.water.advance(to, &Alone);
        from.elapsed().as_secs_f64()
    }
    /// The rim holds at far longer steps than the water, so it takes one for all four.
    fn lead(&mut self) -> f64 {
        let from = Instant::now();
        let now = self.water.now().seconds();
        self.rim
            .meet(&mut self.water, CELL, 4. / 60., self.sea.at(now));
        from.elapsed().as_secs_f64()
    }
}

fn main() {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .expect("one thread");
    pool.install(|| {
        let mut beach = Beach::new();
        let mut least = [f64::MAX; 2];
        let mut before = 0;
        for n in 0..210 {
            if n == 150 {
                (least, before) = ([f64::MAX; 2], beach.water.done.cells);
            }
            let took = [beach.run(), beach.lead()];
            least = [0, 1].map(|i| least[i].min(took[i]));
        }
        let [water, rim] = least.map(|t| t / 4. * 1e3);
        let cells = (beach.water.done.cells - before) as f64 / 240.;
        println!(
            "cost.tick   {:.2} ms, of these the rim {rim:.2}; {cells:.0} cells solved in each",
            water + rim
        );
        println!("cost.cell   {:.0} ns", water / cells * 1e6);

        let waves = airy::sea(3., 9., 3.3, 0.3, 8., 64, 5);
        let ground = |x: f64, z: f64| -60. + x / 150. + 4. * (z / 700.).sin() * (x / 900.).cos();
        let from = Instant::now();
        let window = Window::new([500, 500], [20.; 2], &waves, ground);
        println!("cost.chart  {:.2} s", from.elapsed().as_secs_f64());
        let spot = window.spot(6000., 5000., 0.);
        // 100 points over 10 x 4 m.
        let points: Vec<_> = (0..100_u8)
            .map(|i| [f32::from(i % 20) * 0.5 - 5., f32::from(i / 20) - 2.])
            .collect();
        let ask = best(200, || {
            black_box(spot.near(3.).at(&points));
        });
        println!("cost.ask    {:.3} ms", ask * 1e3);
    });
}
