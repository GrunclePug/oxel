//! Plays a game's snapshots' sound events through the mixer.
//!
//! It only reads snapshots: nothing it does reaches the simulation.

use oxel_audio::{Audio, Bus, Listener, Mixer, Output, Play, SoundBank, SoundId, VoiceId};
use oxel_core::{Snapshot, SoundEvent};

/// A mixer and output fed one tick at a time from snapshots.
pub struct Sounder<O: Output> {
    audio: Audio<O>,
    /// The loops playing for the snapshot's ambience, by sound, in start order.
    loops: Vec<(SoundId, VoiceId)>,
    /// Whether a play error has been logged; later ones are dropped.
    warned: bool,
}

/// The mixer's sound for an event's.
fn sound_of(e: &SoundEvent) -> SoundId {
    SoundId(e.sound.0)
}

impl<O: Output> Sounder<O> {
    /// Plays the sounds of `bank` into `output`.
    pub fn new(bank: SoundBank, output: O) -> Self {
        Self {
            audio: Audio::new(Mixer::new(bank), output),
            loops: Vec::new(),
            warned: false,
        }
    }

    /// The output.
    pub fn output(&self) -> &O {
        &self.audio.output
    }

    /// Takes the output, leaving this sounder to be dropped.
    pub fn into_output(self) -> O {
        self.audio.output
    }

    /// Sets the gain of one bus, or of everything for `None`, from 0 up.
    pub fn set_volume(&mut self, bus: Option<Bus>, gain: f32) {
        match bus {
            Some(bus) => self.audio.mixer.set_bus_gain(bus, gain),
            None => self.audio.mixer.set_master(gain),
        }
    }

    /// Hears `snapshot` from its camera, starts its one-shots on
    /// [`Bus::Sfx`], starts and stops loops on [`Bus::Ambient`] to match its
    /// ambience, and renders one tick of frames to the output. Errors are
    /// logged once and never stop the run.
    pub fn tick(&mut self, snapshot: &Snapshot) {
        let cam = snapshot.camera;
        self.audio
            .mixer
            .set_listener(Listener::from_yaw_pitch(cam.pos, cam.yaw, cam.pitch));
        // Loops whose sound is no longer listed stop.
        let ambience = &snapshot.ambience;
        let mixer = &mut self.audio.mixer;
        self.loops.retain(|&(sound, voice)| {
            let kept = ambience.iter().any(|e| sound_of(e) == sound);
            if !kept {
                mixer.stop(voice);
            }
            kept
        });
        let mut failed = None;
        for e in ambience {
            let sound = sound_of(e);
            match self.loops.iter().find(|(s, _)| *s == sound) {
                Some(&(_, voice)) => {
                    if let Some(pos) = e.pos {
                        mixer.set_position(voice, pos);
                    }
                }
                None => match mixer.play(Play {
                    sound,
                    bus: Bus::Ambient,
                    pos: e.pos,
                    volume: e.volume,
                    pitch: e.pitch,
                    looping: true,
                }) {
                    Ok(voice) => self.loops.push((sound, voice)),
                    Err(err) => failed = Some(err),
                },
            }
        }
        for e in &snapshot.sounds {
            let play = Play {
                sound: sound_of(e),
                bus: Bus::Sfx,
                pos: e.pos,
                volume: e.volume,
                pitch: e.pitch,
                looping: false,
            };
            if let Err(err) = mixer.play(play) {
                failed = Some(err);
            }
        }
        if let Err(err) = self.audio.tick() {
            failed = Some(err);
        }
        if let Some(err) = failed
            && !self.warned
        {
            self.warned = true;
            log::warn!("audio: {err}; later audio errors are not logged");
        }
    }

    /// Voices playing now, loops included.
    pub fn voices(&self) -> usize {
        self.audio.mixer.voices()
    }

    /// Loops playing for the ambience.
    pub fn loops(&self) -> usize {
        self.loops.len()
    }
}

#[cfg(test)]
mod tests {
    use oxel_audio::{CHANNELS, FRAMES_PER_TICK, MemoryOutput, Sound};
    use oxel_core::SoundId as Sim;
    use oxel_core::glam::DVec3;

    use super::*;

    fn bank() -> SoundBank {
        let mut bank = SoundBank::default();
        // 0: a short click, 1: a steady tone to loop.
        bank.add(Sound::new(48_000, vec![0.5; 100]).expect("sound"));
        bank.add(Sound::new(48_000, vec![0.25; 4800]).expect("sound"));
        bank
    }

    fn event(sound: u32, pos: Option<DVec3>) -> SoundEvent {
        SoundEvent {
            sound: Sim(sound),
            pos,
            volume: 1.0,
            pitch: 1.0,
        }
    }

    #[test]
    fn one_shots_play_once_and_loops_follow_the_ambience() {
        let mut s = Sounder::new(bank(), MemoryOutput::default());
        let mut snap = Snapshot::default();
        snap.sounds.push(event(0, None));
        snap.ambience.push(event(1, None));
        s.tick(&snap);
        assert_eq!(s.loops(), 1);
        // The click (100 frames) is over; the loop is not.
        assert_eq!(s.voices(), 1);
        let block = FRAMES_PER_TICK * CHANNELS;
        let h = core::f32::consts::FRAC_1_SQRT_2;
        let first = &s.output().samples[..block];
        assert_eq!(first[0], (0.5 + 0.25) * h);
        assert_eq!(first[200], 0.25 * h);

        // The same ambience next tick keeps the one loop; the one-shot isn't
        // in this snapshot, so it doesn't play again.
        snap.sounds.clear();
        for _ in 0..3 {
            s.tick(&snap);
            assert_eq!((s.loops(), s.voices()), (1, 1));
        }
        assert!(s.output().samples[block..].iter().all(|&x| x == 0.25 * h));

        // Gone from the ambience: the loop fades out and stops.
        snap.ambience.clear();
        s.tick(&snap);
        assert_eq!((s.loops(), s.voices()), (0, 0));
        let last = &s.output().samples[4 * block..];
        assert!(last[0] > 0.0 && last[0] < 0.25 * h, "fading: {}", last[0]);
        assert!(last[2 * 240..].iter().all(|&x| x == 0.0));
    }

    #[test]
    fn sounds_are_heard_from_the_camera() {
        // A click 2 m to the camera's right is louder in the right ear.
        let mut s = Sounder::new(bank(), MemoryOutput::default());
        let mut snap = Snapshot::default();
        snap.sounds.push(event(0, Some(DVec3::new(2.0, 0.0, 0.0))));
        s.tick(&snap);
        let [l, r] = [s.output().samples[0], s.output().samples[1]];
        // Straight to the right: all in the right ear (cos 90 degrees, rounded).
        assert!(r > 0.2 && l.abs() < 1e-6, "{l} {r}");
        // Turned half round, it is on the left.
        let mut s = Sounder::new(bank(), MemoryOutput::default());
        snap.camera.yaw = core::f64::consts::PI;
        s.tick(&snap);
        let [l, r] = [s.output().samples[0], s.output().samples[1]];
        assert!(l > 0.2 && r.abs() < 1e-6, "{l} {r}");
    }

    #[test]
    fn a_bad_event_is_logged_and_the_rest_play() {
        let mut s = Sounder::new(bank(), MemoryOutput::default());
        let mut snap = Snapshot::default();
        snap.sounds.push(event(9, None));
        snap.sounds.push(event(0, None));
        s.tick(&snap);
        assert!(s.warned);
        assert!(s.output().samples[0] > 0.0, "the good sound played");
        assert_eq!(s.output().samples.len(), FRAMES_PER_TICK * CHANNELS);
    }
}
