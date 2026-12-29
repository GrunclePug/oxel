//! What the time of a long drive is spent on. Every tile that is awake gets
//! the first reason that holds for it, and every awake cell is asked whether
//! it still does anything that one could see or feel.
use crate::{
    atlas::{Key, Patch, distance},
    divide::Scenario,
    *,
};
use oxel_systems::GRAVITY;
use std::collections::BTreeMap;
use std::io::Write;
use std::time::Instant;

/// Why a tile is computed, most direct first.
const REASONS: [&str; 9] = [
    "near",
    "soil",
    "snow",
    "water",
    "film",
    "thermal",
    "conducting",
    "forced ring",
    "beside",
];

fn reason(m: &atlas::Atlas, t: &Patch, rings: &[Key]) -> usize {
    if distance(t.key, m.driver) <= 9 {
        0
    } else if t.soil_active {
        1
    } else if t.snow_active {
        2
    } else if t.awake > 0. {
        3
    } else if t.draining || t.film.any() {
        4
    } else if t.thermal {
        5
    } else if t.conducting {
        6
    } else if rings.iter().any(|&k| distance(k, t.key) <= 9) {
        7
    } else {
        8
    }
}

/// Heights at one moment, to find out later what has moved.
type Stand = BTreeMap<Key, Vec<[f32; 3]>>;
fn stand(m: &atlas::Atlas) -> Stand {
    m.patches
        .iter()
        .filter(|t| t.active)
        .map(|t| {
            let cells = t
                .data
                .iter()
                .map(|c| {
                    [
                        c.layer.height() as f32,
                        c.env.snow_depth as f32,
                        c.env.head() as f32,
                    ]
                })
                .collect();
            (t.key, cells)
        })
        .collect()
}

fn resident_mb() -> f64 {
    let pages = std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|s| s.split(' ').nth(1)?.parse::<f64>().ok())
        .unwrap_or(0.);
    pages * 4096e-6
}

/// Milliseconds that this thread has computed. A busy machine does not change it.
pub(crate) fn cpu_ms() -> f64 {
    #[cfg(target_os = "linux")]
    return clock_ms(rustix::time::ClockId::ThreadCPUTime);
    #[cfg(not(target_os = "linux"))]
    0.
}

/// Milliseconds that all threads have computed.
fn all_ms() -> f64 {
    #[cfg(target_os = "linux")]
    return clock_ms(rustix::time::ClockId::ProcessCPUTime);
    #[cfg(not(target_os = "linux"))]
    0.
}

#[cfg(target_os = "linux")]
fn clock_ms(clock: rustix::time::ClockId) -> f64 {
    let now = rustix::time::clock_gettime(clock);
    now.tv_sec as f64 * 1e3 + now.tv_nsec as f64 * 1e-6
}

/// Drive at 10 m/s on a circle through the start with its middle at -X.
fn round(w: &Domain, radius: f64) -> Controls {
    let [x, _, z] = w
        .pose()
        .position
        .relative_to(Location::new(-radius, 0., 0.));
    let [qx, qy, qz, qw] = w.pose().orientation;
    let ahead = [2. * (qx * qz + qw * qy), 1. - 2. * (qx * qx + qy * qy)];
    let v = w.pose().velocity;
    let speed = ahead[0] * v[0] + ahead[1] * v[2];
    let along = z.atan2(x) + 12. / radius;
    let aim = [radius * along.cos() - x, radius * along.sin() - z];
    let bend = (ahead[1] * aim[0] - ahead[0] * aim[1]).atan2(ahead[0] * aim[0] + ahead[1] * aim[1]);
    Controls {
        throttle: (0.6 * (10. - speed) + 0.15).clamp(-1., 1.),
        steer: (1.8 * bend).clamp(-1., 1.),
        ..Default::default()
    }
}

/// `CENSUS=divide|pool|pool-deep|lake|dirt|mud|sand|snow`,
/// `CENSUS_SECONDS` and `CENSUS_OUT` for one JSON line per second. With `CENSUS_ROUND`
/// it drives circles of that radius in m, so that it comes to the same places again,
/// and with `CENSUS_REST` it stands for so many seconds after the drive.
#[test]
#[ignore = "Where the time of a long drive goes"]
fn census() {
    let var = |k: &str, d: &str| std::env::var(k).unwrap_or(d.into());
    let case = var("CENSUS", "pool");
    let seconds: usize = var("CENSUS_SECONDS", "150").parse().unwrap();
    let mut out =
        std::io::BufWriter::new(std::fs::File::create(var("CENSUS_OUT", "/dev/null")).unwrap());
    let bed = |material, depth, moisture, water| {
        Domain::on_test_bed(TestBed {
            material,
            depth,
            moisture,
            water,
            snow_density: 120.,
            step_z: f64::INFINITY,
            ..Default::default()
        })
    };
    let mut w = match case.as_str() {
        "divide" => {
            let mut w = crate::divide::open(Scenario::ProvingGround, 42);
            w.set_wind(Wind {
                speed: 4.,
                towards: 1.9,
                roughness: 0.01,
            });
            w
        }
        "pool" => bed(Material::Dirt, 0.4, 1., 0.08),
        "pool-deep" => bed(Material::Dirt, 0.4, 1., 0.5),
        // A beach that runs out into a lake of 3 m. The pickup circles in the shallows.
        "lake" => Domain::new_with_pickup(|[x, z]: [f64; 2]| crate::Column {
            height: (-0.06 * (z + 6.)).clamp(-3., 2.) + 0.03 * (0.9 * x).sin() * (0.7 * z).cos(),
            soil: [0., 0.6, 0., 0.],
            water_level: Some(0.),
            ..Default::default()
        }),
        "dirt" => bed(Material::Dirt, 0.4, 0.1, 0.),
        "mud" => bed(Material::Mud, 0.6, 0.85, 0.),
        "sand" => bed(Material::Sand, 0.6, 0.02, 0.),
        "snow" => bed(Material::Snow, 0.3, 0., 0.),
        other => panic!("no case {other}"),
    };
    if case == "dirt" {
        w.set_wind(Wind {
            speed: 3.,
            towards: 1.2,
            roughness: 0.005,
        });
    }
    let circling = case.starts_with("pool") || case == "lake";
    let radius: Option<f64> = std::env::var("CENSUS_ROUND")
        .ok()
        .map(|r| r.parse().unwrap());
    let rest: usize = var("CENSUS_REST", "0").parse().unwrap();
    let (mut last, mut way, mut slow) = (w.pose().position, 0., 0);
    let mut before = stand(&w.bed.map);
    let mut spent: BTreeMap<String, f64> = BTreeMap::new();
    let mut parts = [0.; 5];
    let mut worst = 0_f64;
    let mut water_steps = 0;
    // What drawing asks of the tick: a look after each.
    let draws = std::env::var_os("CENSUS_DRAWS").is_some();
    let mut mesh = crate::Mesh::default();
    for tick in 0..(seconds + rest) * 60 {
        let resting = tick >= seconds * 60;
        let steer = if circling {
            0.5
        } else {
            [0., -0.12, 0.05, -0.05, 0.12][(tick / 240) % 5]
        };
        let c = if resting {
            Controls {
                brake: true,
                ..Default::default()
            }
        } else if let Some(r) = radius {
            round(&w, r)
        } else {
            Controls {
                throttle: if circling { 0.6 } else { 1. },
                steer,
                four_wheel_drive: true,
                ..Default::default()
            }
        };
        let begin = Instant::now();
        let thread = cpu_ms();
        w.step(1. / 60., c);
        let ms = begin.elapsed().as_secs_f64() * 1000.;
        worst = worst.max(ms);
        *spent.entry("tick".into()).or_default() += ms;
        *spent.entry("tick cpu".into()).or_default() += cpu_ms() - thread;
        if draws {
            let begin = cpu_ms();
            w.look(w.pose().position, 1800., 2, &mut mesh);
            *spent.entry("look".into()).or_default() += cpu_ms() - begin;
            mesh.draw();
        }
        for s in w.graph().systems() {
            *spent.entry(s.name).or_default() += s.advance_us.unwrap_or_default() / 1000.;
        }
        for (sum, d) in parts
            .iter_mut()
            .zip(w.graph().look(&w.tick.dynamics).durations)
        {
            *sum += d.as_secs_f64() * 1000.;
        }
        water_steps += w.diagnostics().substeps;
        if tick % 60 != 59 {
            continue;
        }
        for t in w.bed.map.patches.iter().chain(&w.bed.map.leaves) {
            for (i, c) in t.data.iter().enumerate() {
                assert!(
                    c.is_sound() && (c.env.snow_swe > 0. || c.env.snow_depth <= 0.),
                    "after {} s, {:?} at level {}, cell {i}: {c:?}",
                    tick / 60,
                    t.key,
                    t.level
                );
            }
        }
        let here = w.pose().position;
        let d = here.relative_to(last);
        way += d[0].hypot(d[2]);
        last = here;
        slow = if d[0].hypot(d[2]) < 1. && !resting {
            slow + 1
        } else {
            0
        };
        if slow >= 4 {
            let turn = if radius.is_some() { -0.3 } else { 0.7 };
            let yaw = w.truck.yaw() + turn;
            w.relocate(here.translated([12. * yaw.sin(), 0., 12. * yaw.cos()]), yaw);
            last = w.pose().position;
            slow = 0;
        }
        let m = &w.bed.map;
        let rings: Vec<_> = m
            .patches
            .iter()
            .filter(|t| t.forcing_site)
            .map(|t| t.key)
            .collect();
        let mut tiles = [0; REASONS.len()];
        let mut cells = [0; REASONS.len()];
        let mut levels = [0; 4];
        // Awake cells that are wet, and those with waves above a height in mm.
        let (mut wet, mut waves) = (0, [0; 5]);
        let mut flows = [0; 3];
        // Cells whose ground or snow, or water, moved within the last second.
        let mut moved = [0; 4];
        let mut asked = 0;
        // Of the water: the cell steps taken and those that each tile needed.
        let (mut taken, mut needed) = (0_f64, 0_f64);
        let steps = w.diagnostics().substeps as f64;
        for t in m.patches.iter().filter(|t| t.active) {
            let why = reason(m, t, &rings);
            tiles[why] += 1;
            cells[why] += t.data.len();
            levels[t.level] += 1;
            let old = before.get(&t.key).filter(|o| o.len() == t.data.len());
            let mut fastest = 0_f64;
            for (i, c) in t.data.iter().enumerate() {
                let (h, u) = (c.env.water.depth, c.env.water.vx.hypot(c.env.water.vz));
                if h > 0. {
                    wet += 1;
                    let wave = 1000. * u * (h / GRAVITY).sqrt();
                    for (n, limit) in waves.iter_mut().zip([0.1, 0.5, 1., 2., 5.]) {
                        *n += usize::from(wave >= limit);
                    }
                    for (n, limit) in flows.iter_mut().zip([0.01, 0.02, 0.05]) {
                        *n += usize::from(u >= limit && h > 1e-3);
                    }
                    fastest = fastest.max(
                        (c.env.water.vx.abs() + c.env.water.vz.abs() + 2. * (GRAVITY * h).sqrt())
                            / t.spacing(),
                    );
                }
                let Some(old) = old else { continue };
                asked += 1;
                let was = old[i].map(f64::from);
                let solid = (c.layer.height() - was[0])
                    .abs()
                    .max((c.env.snow_depth - was[1]).abs());
                moved[0] += usize::from(solid > 1e-4);
                moved[1] += usize::from(solid > 1e-3);
                let surface = (c.env.head() - was[2]).abs();
                moved[2] += usize::from(surface > 5e-4);
                moved[3] += usize::from(solid > 1e-4 || surface > 5e-4 || (u >= 0.02 && h > 1e-3));
            }
            if t.wet {
                taken += steps * t.data.len() as f64;
                needed += (fastest / 60. / 0.5).ceil().max(1.) * t.data.len() as f64;
            }
        }
        before = stand(m);
        let (hot, cold, bytes) = w.residency();
        let list = |names: &[&str], n: &[usize]| {
            names
                .iter()
                .zip(n)
                .map(|(k, v)| format!("\"{k}\":{v}"))
                .collect::<Vec<_>>()
                .join(",")
        };
        let ms = spent
            .iter()
            .map(|(k, v)| format!("\"{k}\":{:.4}", v / 60.))
            .collect::<Vec<_>>()
            .join(",");
        let parts_ms = parts.map(|v| v / 60.);
        writeln!(out,"{{\"case\":\"{case}\",\"s\":{},\"metres\":{way:.1},\"worst\":{worst:.3},\"ms\":{{{ms}}},\"parts\":{parts_ms:.4?},\
            \"tiles\":{{{}}},\"cells\":{{{}}},\"levels\":{levels:?},\"forced\":{},\"wet\":{wet},\"waves\":{waves:?},\"flows\":{flows:?},\
            \"asked\":{asked},\"moved\":{moved:?},\"water_steps\":{:.2},\"taken\":{taken},\"needed\":{needed},\"hot\":{hot},\"cold\":{cold},\"bytes\":{bytes},\
            \"rss_mb\":{:.1},\"particles\":{},\"kmh\":{:.1},\"prints\":{},\"print_bytes\":{},\"silt\":{},\"at\":[{:.1},{:.1}]}}",
            (tick+1)/60,list(&REASONS,&tiles),list(&REASONS,&cells),rings.len(),water_steps as f64/60.,resident_mb(),
            w.particles().len(),w.diagnostics().speed*3.6,m.imprints.len(),m.imprints.bytes(),w.bed.murk.len(),
            here.relative_to(Location::ZERO)[0],here.relative_to(Location::ZERO)[2]).unwrap();
        out.flush().unwrap();
        spent.clear();
        parts = [0.; 5];
        worst = 0.;
        water_steps = 0;
    }
}

/// What put-away tiles hold: bytes per lane, and tiles by the largest change
/// of their ground, snow and water. The rest of a tile is its balance and its
/// place in the map.
#[test]
#[ignore = "What the memory of a long drive is spent on"]
fn cold() {
    let seconds: usize = std::env::var("CENSUS_SECONDS").map_or(60, |s| s.parse().unwrap());
    let mut w = crate::divide::open(Scenario::ProvingGround, 42);
    w.set_wind(Wind {
        speed: 4.,
        towards: 1.9,
        roughness: 0.01,
    });
    let (mut last, mut way, mut slow) = (w.pose().position, 0., 0);
    let mut resident = 0.;
    for tick in 0..seconds * 60 {
        // Before that, all kinds of buffers grow to their size.
        if tick == seconds * 30 {
            resident = resident_mb();
        }
        w.step(
            1. / 60.,
            Controls {
                throttle: 1.,
                steer: [0., -0.12, 0.05, -0.05, 0.12][(tick / 240) % 5],
                four_wheel_drive: true,
                ..Default::default()
            },
        );
        if tick % 60 != 59 {
            continue;
        }
        // A pickup that is stuck fills no memory. Put it further on.
        let here = w.pose().position;
        let d = here.relative_to(last);
        way += d[0].hypot(d[2]);
        slow = if d[0].hypot(d[2]) < 1. { slow + 1 } else { 0 };
        if slow >= 4 {
            let yaw = w.truck.yaw() + 0.7;
            w.relocate(here.translated([12. * yaw.sin(), 0., 12. * yaw.cos()]), yaw);
            slow = 0;
        }
        last = w.pose().position;
    }
    let resident = (resident_mb() - resident) * 7200. / seconds as f64;
    let m = &w.bed.map;
    let mut lanes = BTreeMap::<&str, usize>::new();
    let mut rows = 0;
    // By the largest change: none, 1 um, 10 um, 0.1 mm, 1 mm, more. Tiles, bytes.
    let mut sizes = [[0; 2]; 6];
    for (k, a) in m.dormant.iter() {
        for (lane, n) in a.sizes() {
            *lanes.entry(lane).or_default() += n;
        }
        rows += a.rows();
        let mut most = 0_f64;
        for i in 0..256 {
            let cell = [k[0] * 16 + (i % 16) as i128, k[1] * 16 + (i / 16) as i128];
            let was = m.site.initial(cell);
            let is = a.point(was, i);
            most = most
                .max((is.layer.height() - was.layer.height()).abs())
                .max((is.env.snow_depth - was.env.snow_depth).abs())
                .max((is.env.water.depth - was.env.water.depth).abs());
        }
        let class = [0., 1e-6, 1e-5, 1e-4, 1e-3]
            .iter()
            .filter(|&&l| most > l)
            .count();
        sizes[class][0] += 1;
        sizes[class][1] += a.bytes();
    }
    let (tiles, bytes) = (
        m.dormant.len(),
        m.dormant.values().map(|a| a.bytes()).sum::<usize>(),
    );
    eprintln!(
        "{way:.0} m, {tiles} tiles, {:.2} MB, {rows} cells, {:.0} bytes per tile, {:.1} per cell, {:.0} MB per hour, the process {resident:.0}, balance {:.4e} m3",
        bytes as f64 / 1e6,
        bytes as f64 / tiles as f64,
        bytes as f64 / rows as f64,
        bytes as f64 * 3600. / seconds as f64 / 1e6,
        w.inventory().minerals_m3.iter().sum::<f64>()
    );
    eprintln!("  by largest change 0,1um,10um,0.1mm,1mm,more [tiles, bytes]: {sizes:?}");
    eprintln!("  bytes per lane: {lanes:?}");
}

/// Drives the ring of `examples/tour.rs` for `CENSUS_SECONDS`, parks, and says
/// each few seconds why tiles still count as moving and by how much they do.
#[test]
#[ignore = "What does not come to rest behind a parked truck"]
fn parked() {
    let var = |k: &str, d: &str| std::env::var(k).unwrap_or(d.into());
    let seconds: usize = var("CENSUS_SECONDS", "60").parse().unwrap();
    let rest: usize = var("CENSUS_REST", "30").parse().unwrap();
    let mut w = crate::divide::open(Scenario::ProvingGround, 42);
    w.set_wind(Wind {
        speed: 4.,
        ..Default::default()
    });
    type Seen = BTreeMap<Key, (usize, Vec<[f64; 8]>)>;
    let look = |m: &atlas::Atlas| -> Seen {
        m.patches
            .iter()
            .filter(|t| t.active)
            .map(|t| {
                (
                    t.key,
                    (
                        t.level,
                        t.data
                            .iter()
                            .map(|c| {
                                let e = &c.env;
                                [
                                    c.layer.height() * 1e3,
                                    e.snow_depth * 1e3,
                                    e.snow_temp_c,
                                    (e.snow_swe + e.snow_liquid) * 1e3,
                                    e.snow_liquid * 1e3,
                                    e.water.depth * 1e3,
                                    e.pore_water * 1e3,
                                    c.layer.moisture,
                                ]
                            })
                            .collect(),
                    ),
                )
            })
            .collect()
    };
    for tick in 0..(seconds + rest) * 60 {
        let resting = tick >= seconds * 60;
        let c = if resting {
            Controls {
                brake: true,
                ..Default::default()
            }
        } else {
            round(&w, 500.)
        };
        let report = resting && (tick / 60 - seconds) % 5 == 4;
        let old = (report && tick % 60 == 0).then(|| look(&w.bed.map));
        if let Some(old) = old {
            let begin = all_ms();
            let mut parts: BTreeMap<String, f64> = BTreeMap::new();
            let mut water = [0.; 5];
            for _ in 0..59 {
                w.step(1. / 60., c);
                for s in w.graph().systems() {
                    *parts.entry(s.name).or_default() += s.advance_us.unwrap_or_default() / 59e3;
                }
                for (sum, d) in water
                    .iter_mut()
                    .zip(w.graph().look(&w.tick.dynamics).durations)
                {
                    *sum += d.as_secs_f64() * 1e3 / 59.;
                }
            }
            let ms = (all_ms() - begin) / 59.;
            let d = w.diagnostics();
            println!(
                "{} s at rest: {} awake, {} moving, {} of them far, {ms:.2} ms of processor",
                tick / 60 - seconds + 1,
                d.active_tiles,
                d.dynamic_tiles,
                d.offscreen_tiles
            );
            let mut parts: Vec<_> = parts.into_iter().filter(|p| p.1 > 0.05).collect();
            parts.sort_by(|a, b| b.1.total_cmp(&a.1));
            println!(
                "  by the clock: {} | water {water:.2?}",
                parts
                    .iter()
                    .map(|(k, v)| format!("{k} {v:.2}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            // The pond beside the start, as a whole.
            let (mut area, mut volume, mut level) = (0., 0., 0.);
            let pond = || {
                w.bed
                    .map
                    .patches
                    .iter()
                    .filter(|t| {
                        t.active && (-13..=12).contains(&t.key[0]) && (4..=9).contains(&t.key[1])
                    })
                    .flat_map(|t| t.data.iter().map(|c| (t.key[0], t.area(), &c.env)))
                    .filter(|(_, _, e)| e.water.depth > 0.05)
            };
            for (_, a, e) in pond() {
                area += a;
                volume += a * e.water.depth;
                level += a * e.head();
            }
            level /= area.max(1e-9);
            let (mut moving, mut lifted, mut end) = (0., 0., [[0.; 2]; 3]);
            for (x, a, e) in pond() {
                moving += 500. * a * e.water.depth * (e.water.vx.powi(2) + e.water.vz.powi(2));
                lifted += 4905. * a * (e.head() - level).powi(2);
                let k = if x < -8 {
                    0
                } else if (-2..=2).contains(&x) {
                    1
                } else if x > 7 {
                    2
                } else {
                    continue;
                };
                end[k][0] += a * (e.head() - level);
                end[k][1] += a;
            }
            println!(
                "  pond {area:.0} m2, {volume:.2} m3, level {level:.4} m, moving {moving:.3} J, lifted {lifted:.3} J, left/middle/right {:.2?} mm",
                end.map(|e| 1e3 * e[0] / e[1].max(1e-9))
            );
            let new = look(&w.bed.map);
            // By what holds of a tile: how many, how many of them far, and the largest and middle change per second.
            let mut kinds: BTreeMap<String, (usize, usize, Vec<[f64; 8]>)> = BTreeMap::new();
            for t in
                w.bed.map.patches.iter().filter(|t| {
                    t.active && (t.awake > 0. || t.thermal || t.conducting || t.draining)
                })
            {
                let mut name = String::new();
                for (k, on) in [
                    ("awake ", t.awake > 0.),
                    ("thermal ", t.thermal),
                    ("conducting ", t.conducting),
                    ("draining ", t.draining),
                    ("soil ", t.soil_active),
                    ("snow ", t.snow_active),
                    ("seeping ", t.seeping),
                ] {
                    if on {
                        name += k;
                    }
                }
                let row = kinds.entry(name).or_default();
                row.0 += 1;
                row.1 += usize::from(distance(t.key, w.bed.map.driver) > 9);
                let (Some(a), Some(b)) = (old.get(&t.key), new.get(&t.key)) else {
                    continue;
                };
                if a.0 != b.0 {
                    continue;
                }
                row.2.push(std::array::from_fn(|k| {
                    a.1.iter()
                        .zip(&b.1)
                        .map(|(a, b)| (a[k] - b[k]).abs())
                        .fold(0., f64::max)
                }));
            }
            if std::env::var_os("CENSUS_TILES").is_some() {
                for t in w
                    .bed
                    .map
                    .patches
                    .iter()
                    .filter(|t| t.active && t.awake > 0.)
                {
                    let most = |f: &dyn Fn(&ground::GroundCell) -> f64| {
                        t.data.iter().map(f).fold(f64::MIN, f64::max)
                    };
                    let bed = |c: &ground::GroundCell| c.layer.height();
                    let wet = t.data.iter().filter(|c| c.env.water.depth > 0.).count();
                    println!(
                        "  {:?} level {} wet {wet}/{} deep {:.2} mm fast {:.2} mm/s wave {:.2} mm bed {:.3}..{:.3} m stage {:.4}..{:.4} snow {:.1} mm {:.2} K soil {:.3} m pores {:.2} altered {} calm {:.2} still {:.2}",
                        t.key,
                        t.level,
                        t.data.len(),
                        1e3 * most(&|c| c.env.water.depth),
                        1e3 * most(&|c| if c.env.water.depth > 1e-4 {
                            c.env.water.vx.hypot(c.env.water.vz)
                        } else {
                            0.
                        }),
                        1e3 * most(&|c| c.env.water.vx.hypot(c.env.water.vz)
                            * (c.env.water.depth / GRAVITY).sqrt()),
                        -most(&|c| -bed(c)),
                        most(&bed),
                        -most(&|c| if c.env.water.depth > 1e-4 {
                            -c.env.head()
                        } else {
                            -1e9
                        }),
                        most(&|c| if c.env.water.depth > 1e-4 {
                            c.env.head()
                        } else {
                            -1e9
                        }),
                        1e3 * most(&|c| c.env.snow_depth),
                        -most(&|c| -c.env.snow_temp_c),
                        most(&|c| c.layer.loose_depth()),
                        most(&|c| c.env.pore_water / c.env.pore_capacity().max(1e-9)),
                        t.altered,
                        t.calm,
                        t.still
                    );
                }
            }
            for (name, (n, far, rows)) in kinds {
                let of = |q: f64| -> Vec<String> {
                    (0..8)
                        .map(|k| {
                            let mut v: Vec<_> = rows.iter().map(|r| r[k]).collect();
                            v.sort_by(f64::total_cmp);
                            v.get(((v.len() as f64 - 1.).max(0.) * q) as usize)
                                .map_or("-".into(), |v| format!("{v:.1e}"))
                        })
                        .collect()
                };
                println!(
                    "  {n:4} tiles, {far:4} far: {name}\n       middle {}\n       most   {}",
                    of(0.5).join(" "),
                    of(1.).join(" ")
                );
            }
            continue;
        }
        w.step(1. / 60., c);
    }
    println!(
        "changes per second: ground mm, snow mm, snow temperature K, ice and water of snow mm, its water mm, open water mm, pore water mm, moisture"
    );
}
