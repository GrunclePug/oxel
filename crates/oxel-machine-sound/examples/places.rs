//! Headless listening checks. Fixed sample rate, with position in seconds.
#[path = "support/neutral.rs"]
mod neutral;
use glam::{DVec3, Vec3};
use oxel_audio::{
    SAMPLE_RATE,
    live::{Mix, Playback},
};
use oxel_machine_sound::{Tick, Traffic};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::path::PathBuf::from(std::env::args_os().nth(1).ok_or("supply a directory")?);
    std::fs::create_dir_all(&dir)?;
    oxel_audio::wav::write(&dir.join("neutral.wav"), &neutral::neutral())?;
    for name in ["wind", "river", "rock"] {
        let mut screen = oxel_audio::occlusion::Screen::default();
        let (mut send, mut playback) = Playback::new(Traffic::<1>::default());
        let mut pcm = vec![0.; 2 * SAMPLE_RATE as usize * 8];
        for (i, block) in pcm.chunks_mut(800).enumerate() {
            let t = i as f64 * 400. / f64::from(SAMPLE_RATE);
            let mut tick = Tick::<1>::default();
            let mut mix = Mix {
                speed: 1.,
                volume: 0.6,
                level: true,
                ..Default::default()
            };
            if name == "river" {
                let ears = oxel_audio::Listener::default();
                let x = (4. - t) * 3.;
                for (z, level) in [(-1.8, 0.052), (-3.5, 0.044), (-5.2, 0.045)] {
                    tick.weather.river.line(
                        &ears,
                        [DVec3::new(x - 5., -1.6, z), DVec3::new(x + 5., -1.6, z)],
                        level,
                        2.,
                        |_| 0.,
                    );
                }
            } else if name == "rock" {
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
                let angle = std::f64::consts::TAU * t / 6.;
                let ears = oxel_audio::Listener::from_yaw_pitch(DVec3::ZERO, angle, 0.);
                let breeze = DVec3::X * 18.;
                tick.weather.wind = Vec3::new(
                    breeze.dot(ears.right) as f32,
                    0.,
                    breeze.dot(ears.forward) as f32,
                );
                tick.weather.crowns.add(
                    &ears,
                    DVec3::new(5., 6., -4.),
                    if t >= 6. { 0.02 } else { 0.10 },
                    18.,
                );
                mix.cab = t >= 6.;
                tick.weather.cab = mix.cab;
            }
            send.write((tick, mix));
            playback.fill(block);
        }
        oxel_audio::wav::write(&dir.join(format!("{name}.wav")), &pcm)?;
    }
    Ok(())
}
