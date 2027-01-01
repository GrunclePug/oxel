//! Drive the pickup through the open world and print, for each stretch of the
//! drive, what a tick costs, how much is awake, stored and in memory, and
//! whether water and minerals still add up.
//! `cargo run --release -p oxel-ground --example tour -- <drive> [seconds] [steps a second] [pace of the sky]`
//!
//! `divide` follows a ring 1 km across, and a drive of more than six minutes comes back over its own tracks.
//! `snow`, `sand`, `mud` and `water` circle on one kind of ground. All end with
//! half a minute at rest, in which only what still moves may cost anything.
//! The last line says where the pickup stands and how deep its wheels lie, to
//! compare drives at different steps.
//! With a pace of 1, 60 or 1000 the weather of a January in the Rocky Mountains passes
//! over the drive, at so many seconds of the planet in one of the game.
//! Keep a memory cap on it, as for `drive_bench`.
use oxel_ground::divide::{Scenario, open};
use oxel_ground::sky::{Site, passing};
use oxel_ground::{Controls, Location, Mesh, TyreKind, Wind};
use std::{f64::consts::TAU, time::Instant};

const ROWS: u32 = 24;
/// Radius of a drive in metres.
const WIDE: f64 = 500.;
const TIGHT: f64 = 8.;

/// Processor seconds of this process so far. Other work on the machine
/// lengthens a tick, but hardly this.
fn processor() -> f64 {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let after = stat.rsplit(") ").next().unwrap_or_default();
    let ticks = |n: usize| after.split(' ').nth(n).and_then(|v| v.parse::<f64>().ok());
    (ticks(11).unwrap_or(0.) + ticks(12).unwrap_or(0.)) / 100.
}
fn resident_mb() -> f64 {
    let all = std::fs::read_to_string("/proc/self/statm").unwrap_or_default();
    all.split(' ')
        .nth(1)
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(0.)
        * 4096.
        / 1e6
}
fn percentile(sorted: &[f64], share: f64) -> f64 {
    sorted[((sorted.len() as f64 * share).ceil() as usize).clamp(1, sorted.len()) - 1]
}

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let word = |n: usize| args.get(n).map_or("", String::as_str);
    let number = |n: usize, or: f64| args.get(n).and_then(|v| v.parse().ok()).unwrap_or(or);
    use Scenario::*;
    let (site, ring, centre) = match word(0) {
        "divide" => (ProvingGround, WIDE, [-WIDE, 0.]),
        // The flattest places of 8 m with one kind of ground all over.
        "snow" => (ProvingGround, TIGHT, [171., -69.]),
        "sand" => (SandcastleCoast, TIGHT, [-39., 3.]),
        "mud" => (MudBog, TIGHT, [0., 30.]),
        "water" => (SandcastleCoast, TIGHT, [72., 63.]),
        other => panic!("no drive {other:?}, the first lines of this file list them"),
    };
    let wide = ring == WIDE;
    let pace = if wide { 10. } else { 5. };
    let rate = number(2, 60.);
    let dt = 1. / rate;
    // Whole ticks in some seconds of the game.
    let count = |seconds: f64| (seconds * rate).round() as u32;
    let ticks = count(number(1, 120.));
    let centre = Location::new(centre[0], 0., centre[1]);

    let mut w = open(site, 42);
    w.set_wind(Wind {
        speed: 4.,
        ..Default::default()
    });
    let sky = number(3, 0.);
    if sky > 0. {
        // Rocky Mountain winter climate (39.6 N, 105.9 W, 2600 m).
        let site = Site {
            latitude: 39.6,
            longitude: -105.9,
            height: 2600.,
            ..Site::default()
        };
        let (above, weather) = passing::over(site, (25.5 + 105.9 / 360.) * 86_400.);
        w.set_sky(above, sky);
        w.pass(weather);
    }
    if !wide {
        w.relocate(centre.translated([ring, 0., 0.]), 0.);
    }
    let start = w.inventory();
    let (mut mesh, mut sums) = (Mesh::default(), Vec::new());
    let (mut metres, mut rescues, mut stuck, mut back) = (0., 0, 0., 0u32);
    let mut mark = w.pose().position;
    let mut clock = processor();
    println!(
        "s | m | km/h | tick p50 p95 p99 max ms | processor ms/tick ms/s | mesh ms | tiles awake moving far | patches hot stored | stored MB | parcels | memory MB | water m3 | minerals m3 | rescues"
    );
    let stretch = ticks / ROWS;
    // The mesh is made fifteen times a second, as beside a game.
    let (drawn, check) = (count(1. / 15.).max(1), count(10.));
    for tick in 0..ticks + count(30.) {
        let pose = w.pose();
        let [x, _, z] = pose.position.relative_to(centre);
        let [qx, qy, qz, qw] = pose.orientation;
        let ahead = [2. * (qx * qz + qw * qy), 1. - 2. * (qx * qx + qy * qy)];
        let speed = ahead[0] * pose.velocity[0] + ahead[1] * pose.velocity[2];
        let upright = 1. - 2. * (qx * qx + qz * qz);
        let resting = tick >= ticks;
        // Aim a little further along the ring, and pull in towards it.
        let along = z.atan2(x) + if wide { 12. } else { 3.5 } / ring;
        let aim = [ring * along.cos() - x, ring * along.sin() - z];
        let bend =
            (ahead[1] * aim[0] - ahead[0] * aim[1]).atan2(ahead[0] * aim[0] + ahead[1] * aim[1]);
        // Others spin themselves into the wet sand before they are under way.
        let tyre = if word(0) == "water" {
            TyreKind::OffRoad
        } else {
            TyreKind::default()
        };
        let mut controls = Controls {
            throttle: 0.,
            brake: resting,
            tyre,
            ..Default::default()
        };
        if !resting {
            stuck = if speed.abs() < 0.5 { stuck + dt } else { 0. };
            if stuck > 3. && back == 0 {
                back = count(2.5);
                stuck = 0.;
            }
            controls.throttle = (0.6 * (pace - speed) + 0.15).clamp(-1., 1.);
            controls.steer = (1.8 * bend).clamp(-1., 1.);
            if back > 0 {
                back -= 1;
                (controls.throttle, controls.steer) = (-0.8, -controls.steer);
            }
            // On its side, or hardly any further in ten seconds: a step further on.
            let held = tick % check == check - 1 && {
                let [dx, _, dz] = pose.position.relative_to(mark);
                mark = pose.position;
                dx.hypot(dz) < if wide { 15. } else { 1. }
            };
            if upright < 0.3 || held {
                let on = along + if wide { 20. } else { 4. } / ring;
                w.relocate(
                    centre.translated([ring * on.cos(), 0., ring * on.sin()]),
                    -on % TAU,
                );
                (rescues, back, stuck, mark) = (rescues + 1, 0, 0., w.pose().position);
                continue;
            }
        }
        metres += speed.abs() * dt;
        let t = Instant::now();
        w.step(dt, controls);
        let step = t.elapsed().as_secs_f64() * 1e3;
        let t = Instant::now();
        if tick % drawn == 0 {
            w.mesh(w.pose().position, 1800., 2, &mut mesh);
        }
        sums.push([step, t.elapsed().as_secs_f64() * 1e3 * f64::from(drawn)]);
        if (tick + 1) % if resting { check } else { stretch } == 0 {
            let now = processor();
            let mut steps: Vec<_> = sums.iter().map(|s| s[0]).collect();
            steps.sort_unstable_by(f64::total_cmp);
            let (d, i) = (w.diagnostics(), w.inventory());
            assert!(d.is_finite(), "not finite at tick {tick}");
            let water = i.water_equivalent_m3()
                - start.water_equivalent_m3()
                - d.edit_water_m3
                - d.weather_m3
                - d.tide_m3;
            let minerals = (0..4)
                .map(|k| (i.minerals_m3[k] - start.minerals_m3[k] - d.edit_minerals_m3[k]).abs())
                .fold(0., f64::max);
            let (hot, stored, bytes) = w.residency();
            println!(
                "{:.0} | {metres:.0} | {:.0} | {:.1} {:.1} {:.1} {:.1} | {:.1} {:.0} | {:.1} | {} {} {} | {hot} {stored} | {:.1} | {} | {:.0} | {water:.1e} | {minerals:.1e} | {rescues}{}",
                f64::from(tick + 1) * dt,
                speed * 3.6,
                percentile(&steps, 0.5),
                percentile(&steps, 0.95),
                percentile(&steps, 0.99),
                percentile(&steps, 1.),
                (now - clock) * 1e3 / sums.len() as f64,
                (now - clock) * 1e3 / (sums.len() as f64 * dt),
                sums.iter().map(|s| s[1]).sum::<f64>() / sums.len() as f64,
                d.active_tiles,
                d.dynamic_tiles,
                d.offscreen_tiles,
                bytes as f64 / 1e6,
                d.particles,
                resident_mb(),
                if resting { " at rest" } else { "" },
            );
            sums.clear();
            clock = processor();
        }
    }
    let [x, y, z] = w.pose().position.relative_to(centre);
    let sunk = w
        .pose()
        .wheels
        .map(|wheel| format!("{:.1}", wheel.sinkage * 100.))
        .join(" ");
    println!("stands at {x:.2} {y:.2} {z:.2} m from the middle, wheels {sunk} cm deep");
}
