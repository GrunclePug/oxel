//! Headless listening checks. Fixed sample rate, with position in seconds.
use glam::{DVec3, Vec3};
use oxel_audio::{
    SAMPLE_RATE,
    live::{Mix, Playback},
};
use oxel_machine_sound::{Tick, Traffic};

fn main() {
    let dir = std::path::PathBuf::from(std::env::args_os().nth(1).unwrap());
    for name in ["wind"] {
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
            let angle = std::f64::consts::TAU * t / 6.;
            let ears = oxel_audio::Listener::from_yaw_pitch(DVec3::ZERO, angle, 0.);
            let breeze = DVec3::X * 18.;
            tick.weather.wind = Vec3::new(
                breeze.dot(ears.right) as f32,
                0.,
                breeze.dot(ears.forward) as f32,
            );
            tick.weather
                .crowns
                .add(&ears, DVec3::new(5., 6., -4.), 0.10, 18.);
            mix.cab = t >= 6.;
            tick.weather.cab = mix.cab;
            send.write((tick, mix));
            playback.fill(block);
        }
        oxel_audio::wav::write(&dir.join(format!("{name}.wav")), &pcm).unwrap();
    }
}
