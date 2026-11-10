//! The mixer: voices playing sounds on buses, rendered to interleaved stereo frames.

use glam::DVec3;

use crate::sound::{SoundBank, SoundId};
use crate::spatial::{Falloff, Listener, spatial_gains};
use crate::{AudioError, CHANNELS, SAMPLE_RATE};

/// Most voices that play at once. A new sound beyond it replaces the oldest one-shot.
pub const MAX_VOICES: usize = 64;

/// Frames a stopped voice takes to fade out (5 ms), so it doesn't click.
pub const STOP_FADE_FRAMES: u32 = 240;

/// Lowest and highest pitch a voice plays at.
const PITCH_RANGE: (f32, f32) = (1.0 / 16.0, 16.0);

/// Loudest volume a voice may ask for.
const MAX_VOLUME: f32 = 16.0;

/// One whole sample in the voices' 32.32 fixed-point playback position.
const ONE: u64 = 1 << 32;

/// A group of voices sharing a gain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Bus {
    /// Sound effects: footsteps, swings, splashes.
    Sfx,
    /// Ambient loops: wind, water, rooms.
    Ambient,
    /// Music.
    Music,
}

impl Bus {
    fn index(self) -> usize {
        match self {
            Self::Sfx => 0,
            Self::Ambient => 1,
            Self::Music => 2,
        }
    }
}

/// A playing voice's handle, unique for the mixer's life.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct VoiceId(pub u64);

/// A sound to start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Play {
    /// Which sound.
    pub sound: SoundId,
    /// Which bus it plays on.
    pub bus: Bus,
    /// Where it is in the realm; `None` plays it unplaced, centred, at `volume / sqrt(2)` per ear.
    pub pos: Option<DVec3>,
    /// Linear gain, 0..=16.
    pub volume: f32,
    /// Playback speed, 1 for the sound's own pitch; 1/16..=16.
    pub pitch: f32,
    /// Whether it loops until stopped.
    pub looping: bool,
}

impl Play {
    /// A one-shot effect at `pos` on [`Bus::Sfx`], at full volume and its own pitch.
    pub fn at(sound: SoundId, pos: DVec3) -> Self {
        Self {
            sound,
            bus: Bus::Sfx,
            pos: Some(pos),
            volume: 1.0,
            pitch: 1.0,
            looping: false,
        }
    }

    /// A loop on `bus`, unplaced, at full volume and its own pitch.
    pub fn looped(sound: SoundId, bus: Bus) -> Self {
        Self {
            sound,
            bus,
            pos: None,
            volume: 1.0,
            pitch: 1.0,
            looping: true,
        }
    }
}

#[derive(Clone, Debug)]
struct Voice {
    id: VoiceId,
    sound: SoundId,
    bus: Bus,
    pos: Option<DVec3>,
    volume: f32,
    /// Source samples advanced per output frame, 32.32 fixed point.
    step: u64,
    /// Position in the source, 32.32 fixed point.
    phase: u64,
    looping: bool,
    /// Left and right gains reached at the end of the last block.
    gains: [f32; 2],
    /// Frames left of a stop fade.
    fading: Option<u32>,
}

/// Mixes voices into 48 kHz interleaved stereo.
///
/// Rendering is plain arithmetic in a fixed order over voices kept in start
/// order, so the same calls always give the same bits.
#[derive(Clone, Debug)]
pub struct Mixer {
    bank: SoundBank,
    voices: Vec<Voice>,
    next: u64,
    listener: Listener,
    falloff: Falloff,
    buses: [f32; 3],
    master: f32,
}

impl Mixer {
    /// A silent mixer that plays the sounds in `bank`.
    pub fn new(bank: SoundBank) -> Self {
        Self {
            bank,
            voices: Vec::new(),
            next: 0,
            listener: Listener::default(),
            falloff: Falloff::default(),
            buses: [1.0; 3],
            master: 1.0,
        }
    }

    /// The sounds it plays.
    pub fn bank(&self) -> &SoundBank {
        &self.bank
    }

    /// Starts a voice. Past [`MAX_VOICES`], the oldest one-shot stops at once to make room.
    ///
    /// # Errors
    ///
    /// [`AudioError::UnknownSound`] for a sound not in the bank,
    /// [`AudioError::BadParam`] for a volume or pitch out of range, and
    /// [`AudioError::NoVoice`] when every voice is a loop.
    pub fn play(&mut self, play: Play) -> Result<VoiceId, AudioError> {
        let sound = self
            .bank
            .get(play.sound)
            .ok_or(AudioError::UnknownSound(play.sound.0))?;
        if !(0.0..=MAX_VOLUME).contains(&play.volume) {
            return Err(AudioError::BadParam(format!(
                "volume {} is outside 0..={MAX_VOLUME}",
                play.volume
            )));
        }
        if !(PITCH_RANGE.0..=PITCH_RANGE.1).contains(&play.pitch) {
            return Err(AudioError::BadParam(format!(
                "pitch {} is outside 1/16..=16",
                play.pitch
            )));
        }
        if let Some(p) = play.pos
            && !p.is_finite()
        {
            return Err(AudioError::BadParam(format!("position {p} isn't finite")));
        }
        let ratio = f64::from(sound.rate()) / f64::from(SAMPLE_RATE) * f64::from(play.pitch);
        // At most 192000 / 48000 * 16 = 64 samples per frame: well inside u64.
        let step = (ratio * 4_294_967_296.0).round() as u64;
        if self.voices.len() >= MAX_VOICES {
            let Some(oldest) = self.voices.iter().position(|v| !v.looping) else {
                return Err(AudioError::NoVoice(MAX_VOICES));
            };
            self.voices.remove(oldest);
        }
        let id = VoiceId(self.next);
        self.next += 1;
        let mut voice = Voice {
            id,
            sound: play.sound,
            bus: play.bus,
            pos: play.pos,
            volume: play.volume,
            step,
            phase: 0,
            looping: play.looping,
            gains: [0.0; 2],
            fading: None,
        };
        // A new voice starts at its own gains: its first sample is its onset.
        voice.gains = self.target(&voice);
        self.voices.push(voice);
        Ok(id)
    }

    /// Fades a voice out over [`STOP_FADE_FRAMES`]. Unknown or finished voices are ignored.
    pub fn stop(&mut self, id: VoiceId) {
        if let Some(v) = self.voices.iter_mut().find(|v| v.id == id)
            && v.fading.is_none()
        {
            v.fading = Some(STOP_FADE_FRAMES);
        }
    }

    /// Moves a positional voice; its gains glide to the new place over the next block.
    pub fn set_position(&mut self, id: VoiceId, pos: DVec3) {
        if let Some(v) = self.voices.iter_mut().find(|v| v.id == id)
            && pos.is_finite()
        {
            v.pos = Some(pos);
        }
    }

    /// Places the listener; voices glide to their new gains over the next block.
    pub fn set_listener(&mut self, listener: Listener) {
        self.listener = listener;
    }

    /// The listener.
    pub fn listener(&self) -> &Listener {
        &self.listener
    }

    /// Sets how positional sounds fall off with distance.
    pub fn set_falloff(&mut self, falloff: Falloff) {
        self.falloff = falloff;
    }

    /// Sets a bus's linear gain (clamped to 0..=4).
    pub fn set_bus_gain(&mut self, bus: Bus, gain: f32) {
        self.buses[bus.index()] = clamp_gain(gain);
    }

    /// Sets the master linear gain (clamped to 0..=4).
    pub fn set_master(&mut self, gain: f32) {
        self.master = clamp_gain(gain);
    }

    /// Whether a voice is still playing.
    pub fn is_playing(&self, id: VoiceId) -> bool {
        self.voices.iter().any(|v| v.id == id)
    }

    /// How many voices are playing.
    pub fn voices(&self) -> usize {
        self.voices.len()
    }

    fn target(&self, v: &Voice) -> [f32; 2] {
        let g = v.volume * self.buses[v.bus.index()] * self.master;
        match v.pos {
            Some(p) => {
                let [l, r] = spatial_gains(&self.listener, p, &self.falloff);
                [l * g, r * g]
            }
            None => {
                let c = g * core::f32::consts::FRAC_1_SQRT_2;
                [c, c]
            }
        }
    }

    /// Overwrites `out` (interleaved left, right) with the next `out.len() / 2` frames.
    ///
    /// Each voice's gains move linearly over the block from where the last
    /// block left them to what its position, the listener and the buses ask
    /// for now, so moving sounds pan without steps. One-shots that reach their
    /// end and faded voices are dropped.
    ///
    /// # Panics
    ///
    /// If `out` holds an odd number of samples.
    pub fn render(&mut self, out: &mut [f32]) {
        assert!(
            out.len().is_multiple_of(CHANNELS),
            "a stereo buffer holds whole frames"
        );
        out.fill(0.0);
        let frames = out.len() / CHANNELS;
        if frames == 0 {
            return;
        }
        // Narrowing to f32: a block is far below 2^24 frames.
        let inv = 1.0 / frames as f32;
        let mut i = 0;
        while i < self.voices.len() {
            let target = self.target(&self.voices[i]);
            let v = &mut self.voices[i];
            let samples = self
                .bank
                .get(v.sound)
                .expect("a voice only plays a sound the bank holds")
                .samples();
            let len = u64::try_from(samples.len()).expect("a sound's length fits u64");
            let start = v.gains;
            let mut alive = true;
            for (f, frame) in out.as_chunks_mut::<CHANNELS>().0.iter_mut().enumerate() {
                let idx = v.phase >> 32;
                if idx >= len {
                    alive = false;
                    break;
                }
                let k = f as f32 + 1.0;
                let t = k * inv;
                let mut gl = start[0] + (target[0] - start[0]) * t;
                let mut gr = start[1] + (target[1] - start[1]) * t;
                if let Some(left) = &mut v.fading {
                    if *left == 0 {
                        alive = false;
                        break;
                    }
                    let fade = (*left - 1) as f32 / STOP_FADE_FRAMES as f32;
                    gl *= fade;
                    gr *= fade;
                    *left -= 1;
                }
                let s = sample(samples, v.phase, v.looping);
                frame[0] += s * gl;
                frame[1] += s * gr;
                v.phase += v.step;
                if v.looping && v.phase >> 32 >= len {
                    v.phase -= len * ONE;
                }
            }
            v.gains = target;
            if alive && v.fading != Some(0) {
                i += 1;
            } else {
                self.voices.remove(i);
            }
        }
    }
}

fn clamp_gain(g: f32) -> f32 {
    if g.is_finite() {
        g.clamp(0.0, 4.0)
    } else {
        0.0
    }
}

/// The sample at fixed-point `phase`, linearly interpolated to the next one
/// (the first again for a loop, silence past a one-shot's end).
fn sample(samples: &[f32], phase: u64, looping: bool) -> f32 {
    let idx = usize::try_from(phase >> 32).expect("a sample index fits usize");
    let lo = u32::try_from(phase & (ONE - 1)).expect("the fraction is the low 32 bits");
    // Narrowing to f32: an interpolation weight needs no more.
    let frac = (f64::from(lo) / 4_294_967_296.0) as f32;
    let a = samples[idx];
    let b = match samples.get(idx + 1) {
        Some(&b) => b,
        None if looping => samples[0],
        None => 0.0,
    };
    a + (b - a) * frac
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::Sound;
    use crate::{FRAMES_PER_TICK, checksum};

    const H: f32 = core::f32::consts::FRAC_1_SQRT_2;

    fn bank(sounds: Vec<Sound>) -> SoundBank {
        let mut b = SoundBank::default();
        for s in sounds {
            b.add(s);
        }
        b
    }

    fn render(m: &mut Mixer, frames: usize) -> Vec<f32> {
        let mut out = vec![0.0; frames * CHANNELS];
        m.render(&mut out);
        out
    }

    #[test]
    fn one_shot_plays_its_samples_then_ends() {
        let mut m = Mixer::new(bank(vec![
            Sound::new(SAMPLE_RATE, vec![1.0, 0.5, -0.25]).unwrap(),
        ]));
        let id = m
            .play(Play {
                pos: None,
                ..Play::at(SoundId(0), DVec3::ZERO)
            })
            .unwrap();
        let out = render(&mut m, 5);
        let want = [1.0, 1.0, 0.5, 0.5, -0.25, -0.25, 0.0, 0.0, 0.0, 0.0].map(|s| s * H);
        assert_eq!(out, want);
        assert!(!m.is_playing(id));
        assert_eq!(m.voices(), 0);
    }

    #[test]
    fn resamples_to_the_output_rate() {
        // A 24 kHz ramp plays at half speed: every other output frame is interpolated.
        let mut m = Mixer::new(bank(vec![
            Sound::new(24_000, vec![0.0, 1.0, 2.0, 3.0]).unwrap(),
        ]));
        m.play(Play::looped(SoundId(0), Bus::Music)).unwrap();
        let out = render(&mut m, 10);
        let left: Vec<f32> = out.iter().step_by(2).map(|s| s / H).collect();
        let want = [0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 1.5, 0.0, 0.5];
        for (g, w) in left.iter().zip(want) {
            assert!((g - w).abs() < 1e-6, "{left:?}");
        }
        // Pitch 2 on a 96 kHz sound skips three of every four samples.
        let ramp: Vec<f32> = (0..64).map(|i| i as f32).collect();
        let mut m = Mixer::new(bank(vec![Sound::new(96_000, ramp).unwrap()]));
        m.play(Play {
            pitch: 2.0,
            pos: None,
            ..Play::at(SoundId(0), DVec3::ZERO)
        })
        .unwrap();
        let out = render(&mut m, 20);
        let left: Vec<f32> = out.iter().step_by(2).map(|s| s / H).collect();
        for (i, s) in left.iter().enumerate() {
            let want = if i < 16 { i as f32 * 4.0 } else { 0.0 };
            assert!((s - want).abs() < 1e-4, "{i}: {s}");
        }
    }

    #[test]
    fn positional_voice_follows_the_listener_smoothly() {
        let dc = Sound::new(SAMPLE_RATE, vec![1.0; 48_000]).unwrap();
        let mut m = Mixer::new(bank(vec![dc]));
        m.set_falloff(Falloff {
            behind: 1.0,
            ..Falloff::default()
        });
        m.play(Play::at(SoundId(0), DVec3::new(2.0, 0.0, 0.0)))
            .unwrap();
        // Hard right at 2 m: [0, 0.5].
        let out = render(&mut m, 4);
        assert!(
            out[0].abs() < 1e-6 && (out[1] - 0.5).abs() < 1e-6,
            "{out:?}"
        );
        // Turn to face the sound: the gains glide to centre over the block, no jump.
        m.set_listener(Listener::from_yaw_pitch(
            DVec3::ZERO,
            -core::f64::consts::FRAC_PI_2,
            0.0,
        ));
        let out = render(&mut m, 100);
        let mut prev = [0.0f32, 0.5];
        for f in out.as_chunks::<2>().0 {
            assert!((f[0] - prev[0]).abs() < 0.0051 && (f[1] - prev[1]).abs() < 0.0051);
            prev = [f[0], f[1]];
        }
        let last = &out[out.len() - 2..];
        assert!((last[0] - 0.5 * H).abs() < 1e-6 && (last[1] - 0.5 * H).abs() < 1e-6);
    }

    #[test]
    fn buses_and_master_scale() {
        let dc = Sound::new(SAMPLE_RATE, vec![1.0; 16]).unwrap();
        let mut m = Mixer::new(bank(vec![dc]));
        m.set_bus_gain(Bus::Ambient, 0.5);
        m.set_bus_gain(Bus::Music, 0.25);
        m.set_master(2.0);
        m.play(Play::looped(SoundId(0), Bus::Ambient)).unwrap();
        m.play(Play::looped(SoundId(0), Bus::Music)).unwrap();
        let out = render(&mut m, 4);
        assert!(out.iter().all(|&s| (s - 1.5 * H).abs() < 1e-6), "{out:?}");
        m.set_bus_gain(Bus::Sfx, f32::NAN);
        m.play(Play::at(SoundId(0), DVec3::ZERO)).unwrap();
        let out = render(&mut m, 4);
        assert!(out.iter().all(|&s| (s - 1.5 * H).abs() < 1e-6), "{out:?}");
    }

    #[test]
    fn stop_fades_then_frees_the_voice() {
        let dc = Sound::new(SAMPLE_RATE, vec![1.0; 8]).unwrap();
        let mut m = Mixer::new(bank(vec![dc]));
        let id = m.play(Play::looped(SoundId(0), Bus::Ambient)).unwrap();
        render(&mut m, 10);
        m.stop(id);
        let out = render(&mut m, 300);
        let left: Vec<f32> = out.iter().step_by(2).copied().collect();
        for w in left.windows(2) {
            assert!(w[1] <= w[0]);
        }
        assert!((left[0] - H * 239.0 / 240.0).abs() < 1e-6);
        assert!(left[239..].iter().all(|&s| s == 0.0));
        assert!(!m.is_playing(id));
    }

    #[test]
    fn rejects_bad_plays_and_steals_one_shots() {
        let mut m = Mixer::new(bank(vec![Sound::new(SAMPLE_RATE, vec![1.0; 4]).unwrap()]));
        let ok = Play::at(SoundId(0), DVec3::ZERO);
        let bad = [
            Play {
                sound: SoundId(1),
                ..ok
            },
            Play { volume: -1.0, ..ok },
            Play {
                volume: f32::NAN,
                ..ok
            },
            Play { pitch: 0.0, ..ok },
            Play { pitch: 17.0, ..ok },
            Play {
                pos: Some(DVec3::new(f64::NAN, 0.0, 0.0)),
                ..ok
            },
        ];
        for p in bad {
            assert!(m.play(p).is_err(), "{p:?}");
        }
        let first = m.play(ok).unwrap();
        for _ in 1..MAX_VOICES {
            m.play(Play::looped(SoundId(0), Bus::Ambient)).unwrap();
        }
        assert_eq!(m.voices(), MAX_VOICES);
        // The one-shot makes room; then every voice is a loop.
        m.play(Play::looped(SoundId(0), Bus::Ambient)).unwrap();
        assert!(!m.is_playing(first));
        assert!(matches!(m.play(ok), Err(AudioError::NoVoice(_))));
    }

    /// A scene of every feature, rendered tick by tick: a moving listener,
    /// moving and fixed sounds, a resampled loop, pitch, buses and a stop.
    fn scene() -> Vec<f32> {
        let tone: Vec<f32> = (0..441)
            .map(|i| libm::sinf(i as f32 * core::f32::consts::TAU / 441.0 * 5.0))
            .collect();
        let saw: Vec<f32> = (0..300).map(|i| i as f32 / 150.0 - 1.0).collect();
        let mut m = Mixer::new(bank(vec![
            Sound::new(44_100, tone).unwrap(),
            Sound::new(SAMPLE_RATE, saw).unwrap(),
        ]));
        m.set_bus_gain(Bus::Music, 0.3);
        let amb = m.play(Play::looped(SoundId(0), Bus::Ambient)).unwrap();
        m.play(Play {
            pitch: 0.5,
            ..Play::looped(SoundId(1), Bus::Music)
        })
        .unwrap();
        let moving = m
            .play(Play {
                looping: true,
                ..Play::at(SoundId(1), DVec3::new(-5.0, 0.0, -1.0))
            })
            .unwrap();
        let mut out = Vec::new();
        let mut block = vec![0.0; FRAMES_PER_TICK * CHANNELS];
        for t in 0..30u32 {
            let x = f64::from(t) * 0.4 - 5.0;
            m.set_position(moving, DVec3::new(x, 0.0, -1.0));
            m.set_listener(Listener::from_yaw_pitch(
                DVec3::new(0.0, 0.0, f64::from(t) * 0.1),
                f64::from(t) * 0.05,
                0.0,
            ));
            if t % 7 == 0 {
                m.play(Play {
                    pitch: 1.0 + f32::from(u8::try_from(t).unwrap()) * 0.1,
                    volume: 0.8,
                    ..Play::at(SoundId(0), DVec3::new(3.0, 1.0, -2.0))
                })
                .unwrap();
            }
            if t == 20 {
                m.stop(amb);
            }
            m.render(&mut block);
            out.extend_from_slice(&block);
        }
        out
    }

    #[test]
    fn renders_the_same_bits_every_time() {
        let a = scene();
        let b = scene();
        assert_eq!(a.len(), 30 * FRAMES_PER_TICK * CHANNELS);
        assert!(a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()));
        // Pinned reference: the mix must not change by a bit unless meant to.
        // Reference vectors: the first frames and the whole buffer's checksum.
        let head: Vec<u32> = a[..8].iter().map(|s| s.to_bits()).collect();
        assert_eq!(head, REFERENCE_HEAD, "{head:#010x?}");
        assert_eq!(checksum(&a), REFERENCE_SUM, "{:#018x}", checksum(&a));
    }

    const REFERENCE_HEAD: [u32; 8] = [
        0xbed102ea, 0xbe5c4938, 0xbeb731d9, 0xbe1e0be7, 0xbe9d7e1f, 0xbdc02ec4, 0xbe840217,
        0xbd0ab43a,
    ];
    const REFERENCE_SUM: u64 = 0x341b_cab9_1e75_56aa;
}
