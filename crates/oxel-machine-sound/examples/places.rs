//! Headless listening checks. Fixed sample rate, with position in seconds.
#[path = "support/neutral.rs"]
mod neutral;
use glam::{DVec3, Vec3};
use oxel_audio::{
    Listener, SAMPLE_RATE,
    live::{Mix, Playback},
    weather::{Source, Weather},
};
use oxel_machine_sound::{Tick, Traffic};

fn outdoors(name: &str, t: f64, weather: &mut Weather) {
    if matches!(name, "wind" | "trees") {
        let turn = ((t - 3.) / 4.).clamp(0., 1.);
        let angle = std::f64::consts::PI * turn * turn * (3. - 2. * turn);
        let ears = Listener::from_yaw_pitch(DVec3::ZERO, angle, 0.);
        let breeze = DVec3::X * 16.;
        weather.wind = Vec3::new(
            breeze.dot(ears.right) as f32,
            0.,
            breeze.dot(ears.forward) as f32,
        );
        weather.cab = t >= 11.;
        if name == "trees" {
            let shelter = if weather.cab { 0.2 } else { 1. };
            weather.wind *= 0.55;
            for x in [-5., 0., 5.] {
                weather
                    .crowns
                    .add(&ears, DVec3::new(x, 6., -4.), 0.12 * shelter, 16.);
                weather
                    .grass
                    .add(&ears, DVec3::new(x, -1., -2.), 0.035 * shelter, 10.);
            }
        }
        return;
    }
    let ears = Listener::default();
    let x = (7. - t) * 1.65;
    let bank = |sound: &mut Source, z: f64, level: f32, speed: f32| {
        sound.line(
            &ears,
            [DVec3::new(x - 6., -1.6, z), DVec3::new(x + 6., -1.6, z)],
            level,
            speed,
            |_| 0.,
        );
    };
    match name {
        "river" | "shallows" => {
            // Walk the same route by a deep channel or a broad shelf
            // of shallow water. Keep the far current the same.
            let (near, middle) = if name == "river" {
                (0.012, 0.029)
            } else {
                (0.027, 0.015)
            };
            bank(&mut weather.brook, -1.5, near, 0.7);
            bank(&mut weather.river, -3., middle, 1.7);
            bank(&mut weather.river, -6., 0.034, 2.);
        }
        "brook" => bank(&mut weather.brook, -1.5, 0.014, 0.8),
        "rapids" => {
            bank(&mut weather.falls, -1.5, 0.041, 2.4);
            bank(&mut weather.river, -4., 0.027, 1.6);
        }
        "shore" => bank(&mut weather.shore, -1.5, 0.017, 9.),
        "rain" => {
            weather.water = true;
            weather.rain = 0.009;
            for z in [-1.5, -4., -6.5] {
                bank(&mut weather.rain_on_water, z, 0.010, 0.);
            }
        }
        _ => unreachable!(),
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::path::PathBuf::from(std::env::args_os().nth(1).ok_or("supply a directory")?);
    std::fs::create_dir_all(&dir)?;
    oxel_audio::wav::write(&dir.join("neutral.wav"), &neutral::neutral())?;
    for name in [
        "wind", "trees", "river", "shallows", "brook", "rapids", "shore", "rain", "rock",
    ] {
        let mut screen = oxel_audio::occlusion::Screen::default();
        let (mut send, mut playback) = Playback::new(Traffic::<1>::default());
        let mut pcm = vec![0.; 2 * SAMPLE_RATE as usize * if name == "rock" { 8 } else { 14 }];
        for (i, block) in pcm.chunks_mut(800).enumerate() {
            let t = i as f64 * 400. / f64::from(SAMPLE_RATE);
            let mut tick = Tick::<1>::default();
            let mut mix = Mix {
                speed: 1.,
                volume: 0.6,
                level: true,
                ..Default::default()
            };
            if name == "rock" {
                let ears = oxel_audio::Listener::default();
                let source = DVec3::new(0., -0.6, -10.);
                // Walk parallel to the pickup past a two-metre-radius rock.
                let centre = DVec3::new((4. - t) * 1.16, 0., -5.);
                let fraction = screen.update(t, || {
                    oxel_audio::occlusion::obstruction(&ears, source, |a, b| {
                        let axis = (b - a).normalize();
                        let nearest = a + axis * (centre - a).dot(axis).clamp(0., a.distance(b));
                        nearest.distance_squared(centre) < 4.
                    })
                });
                let machine = &mut tick.machines[0];
                machine.drive = oxel_machine_sound::Drive {
                    recorded: true,
                    hz: 92.,
                    load: 0.52,
                    pipe: 4.,
                    ..Default::default()
                };
                machine.path = oxel_audio::live::Path::new(&ears, source, DVec3::ZERO, false)
                    .occluded(fraction);
                mix.level = false;
            } else {
                outdoors(name, t, &mut tick.weather);
                mix.cab = tick.weather.cab;
            }
            send.write((tick, mix));
            playback.fill(block);
        }
        oxel_audio::wav::write(&dir.join(format!("{name}.wav")), &pcm)?;
    }
    Ok(())
}
