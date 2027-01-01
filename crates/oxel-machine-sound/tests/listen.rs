//! Quantitative checks on the same interleaved stream the device consumes.
use glam::DVec3;
use oxel_audio::{
    Listener, SAMPLE_RATE,
    live::{Mix, Path, Playback},
    weather::Weather,
};
use oxel_machine_sound::{Drive, Machine, Tick, Traffic};
use oxel_vehicle::{Vehicle, fleet};

const RATE: usize = SAMPLE_RATE as usize;

fn running() -> Machine {
    let mut v = Vehicle::new(fleet::pickup());
    v.power.drive.crank = 50. * std::f64::consts::TAU;
    v.power.drive.motor.p = 90_000.;
    v.power.drive.motor.pedal.gas = 1.;
    let path = Path::new(&Listener::default(), -DVec3::Z * 3., DVec3::ZERO, false);
    Machine::vehicle(path, &v)
}

fn mix() -> Mix {
    Mix {
        volume: 0.5,
        speed: 1.,
        level: true,
        ..Default::default()
    }
}

fn render(hz: usize, speed: f32, change: impl Fn(f32, &mut Machine)) -> Vec<f32> {
    render_mix(hz, Mix { speed, ..mix() }, change)
}

fn render_mix(hz: usize, settings: Mix, change: impl Fn(f32, &mut Machine)) -> Vec<f32> {
    let (mut tx, mut play) = Playback::new(Traffic::<1>::default());
    let mut pcm = vec![0.; 4 * RATE];
    let mut machine = running();
    for (i, block) in pcm.chunks_mut(2 * RATE / hz).enumerate() {
        change(i as f32 / hz as f32, &mut machine);
        let tick = Tick {
            machines: [machine],
            ..Default::default()
        };
        tx.write((tick, settings));
        play.fill(block);
    }
    pcm.into_iter().step_by(2).collect()
}

fn rms(pcm: &[f32]) -> f32 {
    (pcm.iter().map(|s| s * s).sum::<f32>() / pcm.len() as f32).sqrt()
}

// One second. Search the harmonics too, so that a pipe resonance an octave
// above the expected note can actually fail the test.
fn strongest(pcm: &[f32]) -> usize {
    let power = |hz: &usize| {
        let step = std::f64::consts::TAU * *hz as f64 / RATE as f64;
        let (sin, cos) = (libm::sin(step), libm::cos(step));
        let (mut x, mut y) = (1., 0.);
        let (mut a, mut b) = (0., 0.);
        for &s in &pcm[RATE..] {
            a += x * f64::from(s);
            b += y * f64::from(s);
            (x, y) = (cos * x - sin * y, sin * x + cos * y);
        }
        a * a + b * b
    };
    (5..=600)
        .max_by(|a, b| power(a).total_cmp(&power(b)))
        .expect("non-empty frequency range")
}

#[test]
fn pickup_banks_at_3000_rpm_and_four_octaves_lower() {
    let machine = running();
    assert_eq!(machine.drive.hz, 150.);
    // The block rocks at half the firing rate.
    for (speed, expected) in [(1., 75), (0.0625, 5)] {
        let pcm = render(60, speed, |_, m| m.drive.recorded = false);
        let tone = strongest(&pcm);
        assert!(tone.abs_diff(expected) <= 1, "{tone} Hz");
    }
}

#[test]
fn tick_rate_and_a_pedal_step_do_not_click_or_change_loudness() {
    let mut levels = Vec::new();
    for hz in [15, 30, 60, 240, 250] {
        let pcm = render(hz, 1., |t, m| {
            m.drive.load = if t < 0.5 { 0. } else { 1. };
            m.drive.hz = 110. + 40. * t;
        });
        let step = pcm
            .windows(2)
            .map(|p| (p[1] - p[0]).abs())
            .fold(0., f32::max);
        let loud = rms(&pcm[RATE..]);
        let quiet = rms(&pcm[RATE / 4..RATE / 2]);
        println!("{hz} ticks/s, RMS {loud:.6}, largest adjacent change {step:.6}");
        assert!(step < 0.07 && loud > quiet * 1.5);
        levels.push(loud);
    }
    for loud in &levels {
        assert!((20. * libm::log10f(loud / levels[0])).abs() < 1.);
    }
}

#[test]
fn a_passing_source_drops_in_pitch() {
    for speed in [-34.3, 34.3] {
        let pcm = render(60, 1., |t, m| {
            m.drive.recorded = false;
            m.path = Path::new(
                &Listener::default(),
                -DVec3::Z * (88. + speed * f64::from(t)),
                -DVec3::Z * speed,
                false,
            );
        });
        let tone = strongest(&pcm);
        let expected = 75. * 343. / (343. + speed);
        assert!(
            (tone as f64 - expected).abs() < 1.5,
            "{tone} Hz, expected {expected}"
        );
    }
}

#[test]
fn several_engines_in_rain_take_no_memory_and_cannot_overload() {
    let (mut tx, mut play) = Playback::new(Traffic::<12>::default());
    let mut tick = Tick {
        machines: [running(); 12],
        weather: Weather {
            wind: glam::Vec3::Z * 25.,
            rain: 0.02,
            roof: true,
            water: false,
            ..Default::default()
        },
        ..Default::default()
    };
    // The cranks start at different angles. Sweep through beats so their
    // peaks coincide and the limiter really has to work.
    tick.sound.engine = 2.;
    for (i, machine) in tick.machines.iter_mut().enumerate() {
        machine.drive.hz = 125. + 4. * i as f32;
        machine.drive.load = 1.;
    }
    let mut output = [0.; 514];
    let mut peak = 0_f32;
    let stats = allocation_counter::measure(|| {
        for i in 0..100 {
            tick.machines[0].drive = Drive {
                marine: true,
                gear: i / 20,
                ..tick.machines[0].drive
            };
            tx.write((
                tick,
                Mix {
                    volume: 1.,
                    level: false,
                    ..mix()
                },
            ));
            play.fill(&mut output);
            for s in output {
                assert!(s.abs() < 1.);
                peak = peak.max(s.abs());
            }
        }
    });
    assert!(peak > 0.85, "peak {peak}");
    assert_eq!(stats.count_total, 0);
}

#[test]
fn changing_worlds_discards_sound_still_crossing_the_old_one() {
    let (mut tx, mut play) = Playback::new(Traffic::<1>::default());
    let mut drive = running();
    drive.path = Path::new(&Listener::default(), -DVec3::Z * 68.6, DVec3::ZERO, false);
    let mut tick = Tick {
        machines: [drive],
        ..Default::default()
    };
    tx.write((tick, mix()));
    let mut before = [0.; 9600];
    play.fill(&mut before);
    assert!(before.iter().all(|&s| s == 0.));
    tick.events.reset();
    tick.machines[0].drive = Drive::default();
    let mut after = vec![0.; 48000];
    let stats = allocation_counter::measure(|| {
        tx.write((tick, mix()));
        play.fill(&mut after);
    });
    assert_eq!(stats.count_total, 0);
    assert!(after.iter().all(|&s| s == 0.));
}

#[test]
fn a_launch_reaches_the_listener_even_after_cutoff() {
    use oxel_machine_sound::Fire;
    let (mut tx, mut play) = Playback::new(Traffic::<0>::default());
    let mut tick = Tick::default();
    let path = Path::new(&Listener::default(), -DVec3::Z * 68.6, DVec3::ZERO, false);
    let mut pcm = vec![0.; RATE * 2];
    for (i, block) in pcm.chunks_mut(1600).enumerate() {
        tick.fire[0] = Fire {
            path,
            width: 1.4,
            jet: if i < 12 { 2e9 } else { 0. },
            heat: 0.,
        };
        tx.write((tick, mix()));
        play.fill(block);
    }
    assert!(pcm[..19_198].iter().all(|&s| s == 0.));
    assert!(rms(&pcm[20_000..37_000]) > 0.005);
    assert!(rms(&pcm[80_000..]) < 1e-6);
}

#[test]
fn knocks_rain_wake_and_rockets_share_the_callback_without_allocating() {
    use oxel_audio::live::impacts::{Blow, Material};
    use oxel_machine_sound::{Fire, Water};
    let (mut tx, mut play) = Playback::new(Traffic::<12>::default());
    let drive = running();
    let path = drive.path;
    let mut tick = Tick {
        machines: [drive; 12],
        water: Water {
            path,
            speed: 12.,
            bow: 7500.,
            spray: 0.2,
            wash: 24_000.,
        },
        fire: [Fire {
            path,
            jet: 1e9,
            heat: 3e8,
            width: 1.,
        }; 3],
        weather: Weather {
            rain: 0.01,
            wind: glam::Vec3::Z * 20.,
            water: true,
            roof: false,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut pcm = [0.; 1600];
    let stats = allocation_counter::measure(|| {
        for i in 0..60 {
            tick.events.push(
                path,
                Blow::hit(Material::Steel, 0.25, 1. + f64::from(i), 3.),
            );
            tx.write((tick, mix()));
            play.fill(&mut pcm);
            assert!(pcm.iter().all(|x| x.abs() < 1.));
        }
    });
    assert!(rms(&pcm) > 0.01);
    assert_eq!(stats.count_total, 0);
}

/// Integrate one-sided power in 25 Hz bins after a second to settle.
fn spectrum(pcm: &[f32]) -> (f64, f64, f64, f64) {
    const N: usize = RATE / 25;
    let frames = pcm[RATE..].as_chunks::<N>().0;
    let windowed: Vec<_> = frames
        .iter()
        .step_by((frames.len() / 32).max(4))
        .flatten()
        .enumerate()
        .map(|(i, &sample)| {
            let phase = std::f64::consts::TAU * (i % N) as f64 / N as f64;
            f64::from(sample) * (1. - libm::cos(phase))
        })
        .collect();
    let mut total = 0_f64;
    let mut high = 0.;
    let mut presence = 0.;
    let mut bass = 0.;
    let mut moment = 0.;
    for bin in 1..=N / 2 {
        let hz = (bin * 25) as f64;
        let angle = std::f64::consts::TAU * hz / RATE as f64;
        let (sin, cos) = (libm::sin(angle), libm::cos(angle));
        for frame in windowed.as_chunks::<N>().0 {
            let (mut a, mut b) = (0., 0.);
            for &sample in frame {
                (a, b) = (cos * a - sin * b + sample, sin * a + cos * b);
            }
            let power = a * a + b * b;
            if hz < 200. {
                bass += power;
            }
            if hz > 2000. {
                high += power;
                if hz <= 4000. {
                    presence += power;
                }
            }
            moment += power * hz;
            total += power;
        }
    }
    (
        moment / total,
        10. * libm::log10(high / total),
        10. * libm::log10(presence / total),
        bass / total,
    )
}

#[test]
fn idle_has_overtones_and_load_keeps_detail_without_hiss() {
    let idle = render(60, 1., |_, m| {
        m.drive.recorded = false;
        m.drive.hz = 30.;
        m.drive.cycle = Default::default();
        m.drive.load = 0.;
    });
    let pull = render(60, 1., |_, m| {
        m.drive.recorded = false;
        m.drive.load = 1.
    });
    let (centre, _, _, _) = spectrum(&idle);
    let (_, high, _, _) = spectrum(&pull);
    println!("Idle centre {centre:.1} Hz, loaded power above 2 kHz {high:.1} dB");
    assert!(centre > 125.);
    // Stay near the V6 acceleration median in engines/README.md. A
    // single low firing tone can pass a check based on idle alone.
    assert!((-23. ..=-17.).contains(&high));
}

#[test]
fn fleet_selects_the_dyno_and_tracks_brake_torque() {
    use oxel_machine_sound::Engine;
    for (build, bank) in [
        (fleet::pickup(), Engine::Pickup),
        (fleet::motorcycle(), Engine::Motorcycle),
        (fleet::buggy(), Engine::Buggy),
        (fleet::sixwheeler(), Engine::SixWheeler),
        (fleet::rally(), Engine::Rally),
        (fleet::sedan(), Engine::Sedan),
    ] {
        let mut v = Vehicle::new(build);
        let d = &mut v.power.drive;
        d.crank = 0.7 * v.power.make.limit;
        d.motor.p = d.motor.air.pressure;
        d.motor.pedal.gas = 1.;
        let pull = Machine::vehicle(Path::default(), &v).drive;
        assert_eq!(pull.engine, bank);
        assert!(pull.load > 0.9, "{bank:?} {}", pull.load);
        // Same speed and pressure. The closed pedal cuts fuel on overrun.
        v.power.drive.motor.pedal.gas = 0.;
        let overrun = Machine::vehicle(Path::default(), &v).drive;
        assert_eq!(overrun.hz, pull.hz);
        assert_eq!(overrun.load, 0.);
    }
}

#[test]
fn the_starter_and_waterline_do_not_select_the_load_or_bank() {
    use oxel_machine_sound::Engine;
    let v = Vehicle::new(fleet::pickup());
    let make = &v.power.make;
    let mut piston = v.power.drive.motor;
    piston.air.pressure = 55_000.;
    piston.p = 0.8 * piston.air.pressure;
    piston.pedal.gas = 0.5;
    let drive = |motor, wet| Drive::piston(Engine::Outboard, make, &motor, 30., 1, 1., wet);
    let dry = drive(piston, false);
    piston.pedal.starter = true;
    let wet = drive(piston, true);
    assert_eq!(dry.engine, Engine::Outboard);
    assert_eq!(wet.engine, dry.engine);
    assert_eq!(wet.load, dry.load);
    assert!((0. ..1.).contains(&dry.load), "{}", dry.load);
}

#[test]
fn each_engine_source_has_its_own_path_and_no_static_pressure() {
    let mut levels = [[0.; 3]; 2];
    for (i, load) in [0., 1.].into_iter().enumerate() {
        for source in 0..3 {
            let pcm = render(60, 1., |_, machine| {
                machine.drive.load = load;
                let mut paths = [Path::default(); 3];
                paths[source] = machine.path;
                machine.engine_paths = Some(paths);
            });
            let steady = &pcm[RATE..];
            let mean = steady.iter().sum::<f32>() / RATE as f32;
            let level = rms(steady);
            assert!(
                level > 0.0005 && mean.abs() < 0.01 * level,
                "{source} {level} {mean}"
            );
            levels[i][source] = level;
        }
    }
    // The open throttle admits the pressure pulse at the intake mouth.
    assert!(levels[1][1] > 8. * levels[0][1], "{levels:?}");
}

#[test]
fn a_wheel_entering_range_cannot_restart_an_audible_motor() {
    let path = running().path;
    let render_paths = |bring_centre_in: bool| {
        render(60, 1., |t, machine| {
            machine.engine_paths = Some([path; 3]);
            machine.path = path;
            if !bring_centre_in || t < 0.8 {
                machine.path = Path::default();
            }
        })
    };
    let motor_only = render_paths(false);
    assert!(rms(&motor_only[RATE..]) > 0.01);
    assert_eq!(motor_only, render_paths(true));
}

#[test]
fn starter_overrun_and_limiter_follow_fuel_without_losing_speed() {
    use oxel_vehicle::burn::piston::rpm;
    use oxel_machine_sound::Engine;
    let v = Vehicle::new(fleet::pickup());
    let make = &v.power.make;
    let mut motor = v.power.drive.motor;
    let drive = |motor, w, gear| Drive::piston(Engine::Pickup, make, &motor, w, gear, 4., false);
    motor.pedal.starter = true;
    motor.fires = false;
    let start = drive(motor, rpm(150.), 0);
    assert!(start.hz > 0. && start.cycle.starter);
    assert_eq!(start.cycle.cut, 1.);
    assert_eq!(start.load, 0.);
    let stalled = drive(motor, rpm(350.), 1);
    assert!(stalled.cycle.brake > 0. && stalled.cycle.brake < 0.5);
    motor.fires = true;
    motor.pedal.starter = false;
    motor.pedal.gas = 1.;
    motor.p = motor.air.pressure;
    let rich = drive(motor, rpm(4400.), 2);
    assert!(rich.cycle.surplus > 0. && rich.cycle.oxygen == 0.);
    assert!(rich.cycle.jet > 200.);
    let limit = drive(motor, make.limit, 2);
    assert!((limit.cycle.cut - 0.5).abs() < 1e-5);
    let beyond = drive(motor, make.limit * 1.02, 2);
    assert_eq!(beyond.cycle.cut, 1.);
    assert_eq!(beyond.cycle.oxygen, 0.);
    assert!(beyond.cycle.induction > 0.8);
    assert_eq!(beyond.cycle.surplus, 0.);
    motor.pedal.gas = 0.;
    let brake = drive(motor, rpm(4400.), 2);
    assert_eq!(brake.hz, rich.hz);
    assert_eq!(brake.cycle.cut, 1.);
    assert!(brake.cycle.brake > 0. && brake.cycle.oxygen > 0.);
    assert_eq!(drive(motor, rpm(4400.), 0).cycle.brake, 0.);
}

#[test]
fn pickup_keeps_the_low_orders_and_the_open_air_detail() {
    let mut v = Vehicle::new(fleet::pickup());
    let offsets = Machine::engine_offsets(&v);
    let paths =
        offsets.map(|p| Path::new(&Listener::default(), p + 7. * DVec3::Z, DVec3::ZERO, false));
    // The pass in engines/README.md has 49–53% below 200 Hz, and
    // −19 to −15 dB between 2 and 4 kHz. Allow for the moving mic
    // position relative to the truck and the unknown gear.
    for rpm in [4300., 4800., 5250.] {
        v.power.drive.crank = oxel_vehicle::burn::piston::rpm(rpm);
        v.power.drive.motor.p = 0.94 * v.power.drive.motor.air.pressure;
        v.power.drive.motor.pedal.gas = 1.;
        let drive = Machine::vehicle(Path::default(), &v).drive;
        let pull = render(60, 1., |_, m| {
            m.drive = drive;
            m.drive.recorded = false;
            m.engine_paths = Some(paths);
        });
        let (centre, _, band, bass) = spectrum(&pull);
        println!("{rpm} rpm, {centre:.0} Hz, 2–4 kHz {band:.1} dB, bass {bass:.2}");
        assert!((0.25..=0.70).contains(&bass));
        assert!((200. ..=610.).contains(&centre));
        assert!((-24. ..=-12.).contains(&band));
    }
}

#[test]
fn cruising_in_the_pickup_cab_keeps_the_firing_note_and_overtones() {
    let offsets = Machine::engine_offsets(&Vehicle::new(fleet::pickup()));
    let paths = offsets.map(|p| {
        Path::new(
            &Listener::default(),
            p - DVec3::new(-0.35, 0.68, 0.12),
            DVec3::ZERO,
            false,
        )
    });
    let cruise = render_mix(60, Mix { cab: true, ..mix() }, |_, m| {
        m.engine_paths = Some(paths);
        m.drive = Drive {
            hz: 67.5,
            pipe: 4.11,
            load: 0.18,
            ..Default::default()
        };
    });
    let (centre, high, _, bass) = spectrum(&cruise);
    println!("Cruise {centre:.0} Hz, treble {high:.1} dB, bass {bass:.2}");
    // Open-window V6 cab recording, with room for the closed cab filter.
    assert!((145. ..=290.).contains(&centre));
    assert!((0.25..=0.78).contains(&bass));
    assert!((-35. ..=-23.).contains(&high));
}

#[test]
fn pickup_pulses_vary_between_two_turns_of_the_crank() {
    let offsets = Machine::engine_offsets(&Vehicle::new(fleet::pickup()));
    let paths =
        offsets.map(|p| Path::new(&Listener::default(), p + 7. * DVec3::Z, DVec3::ZERO, false));
    let pcm = render(60, 1., |_, m| {
        m.engine_paths = Some(paths);
    });
    // At 3000 rpm the whole firing pattern repeats every 40 ms.
    // Compare pressure at matching crank angles across successive cycles.
    let period = RATE / 25;
    let x = &pcm[RATE..];
    let mut change = 0.;
    let mut power = 0.;
    for (&a, &b) in x.iter().zip(&x[period..]) {
        change += (a - b) * (a - b);
        power += a * a + b * b;
    }
    let variation = change / power;
    println!("Cycle variation {variation:.4}");
    assert!((0.10..0.90).contains(&variation));
}

#[test]
fn recorded_pickup_follows_the_crank_through_start_and_stop() {
    let m = running();
    assert!(m.drive.recorded);
    let pcm = render(60, 1., |t, m| {
        m.drive.hz = if t < 0.4 {
            7.5
        } else {
            30. * ((1.7 - t) / 0.5).clamp(0., 1.)
        };
        m.drive.cycle.coasting = true;
        m.drive.cycle.starter = t < 0.4;
        m.drive.cycle.cut = f32::from(t < 0.4 || t > 1.2);
        m.drive.load = 0.;
    });
    let level = |n: usize| rms(&pcm[n * 4800..(n + 1) * 4800]);
    assert!(level(2) > 0.0001 && level(8) > level(2));
    assert!(level(13) > level(8) * 0.3);
    println!(
        "Crank, run, coast, last stroke, echo {:?}",
        [2, 8, 13, 16, 19].map(level)
    );
    assert!(level(13) > level(16) && level(16) > 0.);
    // The last stroke still has to travel, then the outdoor returns decay.
    assert!(level(19) < 1e-6 && pcm[2 * RATE - RATE / 100..].iter().all(|&x| x == 0.));
}

#[test]
fn recorded_pull_keeps_air_at_seven_metres() {
    let offsets = Machine::engine_offsets(&Vehicle::new(fleet::pickup()));
    let paths =
        offsets.map(|p| Path::new(&Listener::default(), p + 7. * DVec3::Z, DVec3::ZERO, false));
    let pcm = render(60, 1., |_, m| {
        m.engine_paths = Some(paths);
        m.drive.load = 1.;
        m.drive.cycle.jet = 185.;
    });
    let (centre, high, _, bass) = spectrum(&pcm);
    println!("Recorded pull {centre:.0} Hz above 2 kHz {high:.1} dB bass {bass:.2}");
    // The open-air pass has about 50% low orders and -17 dB of upper
    // detail. Leave room for a different gear and direction of travel.
    assert!((0.20..0.8).contains(&bass) && (240. ..650.).contains(&centre));
    assert!((-21. ..-11.).contains(&high));
}

#[path = "../examples/support/neutral.rs"]
mod neutral;

#[test]
fn lifting_off_keeps_the_recorded_burble_until_idle() {
    const WINDOW: usize = RATE / 20;
    // Integrate once so we can try every possible 50 ms window, including
    // a dip straddling the boundary between two consecutive windows.
    let mut power = vec![0.];
    let mut sum = 0.;
    for pair in neutral::neutral().as_chunks::<2>().0 {
        let x = 0.5 * f64::from(pair[0] + pair[1]);
        sum += x * x;
        power.push(sum);
    }
    let db = |i: usize| 10. * libm::log10((power[i + WINDOW] - power[i]) / WINDOW as f64);
    let mut idle: Vec<_> = (32..45).map(|w| db(w * WINDOW)).collect();
    idle.sort_by(f64::total_cmp);
    let idle = idle[idle.len() / 2];
    // From before the pedal comes up to the return to idle. The bounds
    // are from the Caprice at 12.8–16.25 s, with idle at 48–52.5 s.
    for (start, end) in [(54, 92), (140, 164)] {
        let levels: Vec<_> = (start * WINDOW..=(end - 1) * WINDOW).map(db).collect();
        for (stride, floor, limit) in [(WINDOW, -0.83, 4.92), (1, -1.46, 5.07)] {
            let quietest = levels
                .iter()
                .step_by(stride)
                .copied()
                .fold(f64::INFINITY, f64::min)
                - idle;
            let step = levels
                .iter()
                .zip(&levels[WINDOW..])
                .step_by(stride)
                .map(|(a, b)| (a - b).abs())
                .fold(0., f64::max);
            assert!(
                quietest >= floor && step <= limit,
                "low {quietest} dB, step {step} dB"
            );
        }
    }
}

#[test]
fn gusts_and_water_keep_the_colour_and_rhythm_of_the_field_recordings() {
    let measure = |weather: Weather| {
        let mut air = oxel_audio::weather::Air::default();
        air.tune(weather);
        let mono: Vec<_> = (0..24 * RATE).map(|_| air.sample()[0]).collect();
        let (centre, _, _, bass) = spectrum(&mono);
        let levels: Vec<_> = mono[RATE..]
            .as_chunks::<{ RATE / 8 }>()
            .0
            .iter()
            .map(|part| 20. * libm::log10f(rms(part)))
            .collect();
        let mean = levels.iter().sum::<f32>() / levels.len() as f32;
        let variance =
            levels.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>() / levels.len() as f32;
        println!(
            "{centre:.0} Hz, {bass:.2} below 200 Hz, {:.2} dB modulation",
            variance.sqrt()
        );
        (centre, bass, variance.sqrt())
    };
    // Sources and intervals in oxel-audio/recordings/NOTICES.md. Use the
    // standard deviation of successive 125 ms levels to distinguish real
    // changes in intensity from a constant wash with the same spectrum.
    let (wind, low, gusts) = measure(Weather {
        wind: glam::Vec3::Z * 16.,
        ..Default::default()
    });
    // Braddons Lookout, after trimming rumble, 159 Hz and 4.22 dB.
    assert!((55. ..260.).contains(&wind) && low > 0.75 && (2.7..5.6).contains(&gusts));
    let mut point = oxel_audio::weather::Source::default();
    point.add(&Listener::default(), -DVec3::Z * 2., 0.15, 3.);
    let (river, _, rush) = measure(Weather {
        river: point,
        ..Default::default()
    });
    // River rapids at 1173 Hz and 1.20 dB, small brook at 2000 Hz and 3.71 dB.
    assert!((900. ..1450.).contains(&river) && (0.75..1.65).contains(&rush));
    let (brook, _, gurgle) = measure(Weather {
        brook: point,
        ..Default::default()
    });
    assert!((1550. ..2600.).contains(&brook) && (2.5..5.1).contains(&gurgle));
    let (rain, _, _) = measure(Weather {
        rain: 0.01,
        rain_on_water: point,
        water: true,
        ..Default::default()
    });
    assert!(rain > river * 1.6);
}

#[test]
fn field_recordings_join_without_allocating_in_playback() {
    let (mut tx, mut playback) = Playback::new(Traffic::<0>::default());
    let mut point = oxel_audio::weather::Source::default();
    point.line(
        &Listener::default(),
        [-DVec3::X * 6., DVec3::X * 6.],
        0.02,
        6.,
        |_| 0.,
    );
    let tick = Tick::<0> {
        weather: Weather {
            wind: glam::Vec3::X * 16.,
            crowns: point,
            grass: point,
            wires: point,
            brook: point,
            river: point,
            shore: point,
            falls: point,
            rain_on_water: point,
            rain: 0.008,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut block = [0.; 1600];
    let stats = allocation_counter::measure(|| {
        // Pass the first overlap on all three heads of every take.
        for _ in 0..(10 * RATE / (block.len() / 2)) {
            tx.write((tick, mix()));
            playback.fill(&mut block);
            assert!(block.iter().all(|x| x.abs() < 1.));
        }
    });
    assert!(rms(&block) > 0.001);
    assert_eq!(stats.count_total, 0);
}

#[path = "../examples/support/wall.rs"]
mod wall;

#[test]
fn a_wall_dulls_the_middle_blip_and_the_last_one_is_clear_again() {
    let clear = wall::walk(false);
    let covered = wall::walk(true);
    let second = 2 * RATE;
    assert_eq!(covered[..2 * second], clear[..2 * second]);
    let ratio = |i, j| rms(&covered[i * second..j * second]) / rms(&clear[i * second..j * second]);
    // With automatic levelling on, the fully screened middle blip
    // should still lose 9–13 dB, then regain its level in the open.
    assert!((0.22..0.36).contains(&ratio(4, 6)));
    assert!((0.99..1.01).contains(&ratio(8, 10)));
    let treble = |pcm: &[f32]| {
        // The first second lets the screen settle. Compare the fraction
        // of power above 2 kHz through the blip and its return to idle.
        let mono: Vec<_> = pcm[3 * second..6 * second]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|[a, b]| (a + b) * 0.5)
            .collect();
        spectrum(&mono).1
    };
    assert!(treble(&covered) < treble(&clear) - 7.);
}

#[test]
fn changing_and_stopping_animal_calls_never_allocates() {
    use oxel_audio::live::calls::{Calls, Kind};
    let (mut tx, mut playback) = Playback::new(Traffic::<1>::default());
    let path = Path::new(&Listener::default(), DVec3::X * 5., DVec3::ZERO, false);
    let mut tick = Tick::default();
    let mut block = [0.; 1600];
    let mut peak = 0_f32;
    let stats = allocation_counter::measure(|| {
        for i in 0..100 {
            tick.calls = Calls::default();
            for j in 0..16 {
                tick.calls
                    .push(i / 20 * 16 + j, path, Kind::Robin.take(j as u8), 0.25, 0.1);
            }
            tx.write((tick, mix()));
            playback.fill(&mut block);
            peak = block.iter().fold(peak, |a, x| a.max(x.abs()));
        }
        tx.write((Tick::default(), mix()));
        for _ in 0..6 {
            playback.fill(&mut block);
        }
    });
    assert_eq!(stats.count_total, 0);
    assert!(peak > 0.01 && block.iter().all(|&x| x == 0.));
}

#[test]
fn recorded_water_uses_the_water_control_and_allocates_nothing() {
    use oxel_audio::live::calls::{Calls, Kind};
    let (mut tx, mut playback) = Playback::new(Traffic::<1>::default());
    let path = Path::new(&Listener::default(), DVec3::X * 5., DVec3::ZERO, false);
    let mut tick = Tick::default();
    tick.sound.animals = 0.;
    tick.sound.knocks = 0.;
    let mut block = [0.; 1600];
    let mut peak = [0_f32; 2];
    let stats = allocation_counter::measure(|| {
        for i in 0..120 {
            tick.runoff = Calls::default();
            for (j, kind) in [Kind::Drip, Kind::Trickle].into_iter().enumerate() {
                tick.runoff.push(
                    i / 15 * 2 + j as u64,
                    path,
                    kind.take((i / 15) as u8),
                    0.,
                    0.02,
                );
            }
            tick.sound.water = f64::from(i < 60);
            tx.write((tick, mix()));
            playback.fill(&mut block);
            if !(60..70).contains(&i) {
                let p = &mut peak[usize::from(i >= 70)];
                *p = block.iter().fold(*p, |a, x| a.max(x.abs()));
            }
        }
    });
    assert_eq!(stats.count_total, 0);
    assert!(peak[0] > 0.001 && peak[1] == 0., "{peak:?}");
}
