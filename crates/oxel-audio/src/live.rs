//! Continuous sound. Only the audio thread touches the generators and their delay lines.
//! The simulation replaces a complete snapshot. A late callback takes the newest one.
pub mod calls;
pub mod impacts;
use crate::{Falloff, Listener, SAMPLE_RATE, spatial::ear_gains};
use glam::DVec3;

const RATE: f32 = SAMPLE_RATE as f32;
const AIR: f32 = 343.;
const UNDERWATER: f32 = 480.;
const HISTORY: usize = 65_536;
pub const REACH: f64 = 300.;

/// A source relative to the ears. Positive radial speed means moving away.
#[derive(Clone, Copy, Default)]
pub struct Path {
    gains: [f32; 2],
    filter: f32,
    delay: f32,
    slope: f32,
    lag: f32,
}

impl Path {
    pub fn audible(&self) -> bool {
        self.gains != [0.; 2]
    }

    /// Several outlets can share a flight path while differing in
    /// radiated pressure and whether the outlet is under water.
    pub fn emitted(mut self, pressure: f32, submerged: bool) -> Self {
        if !pressure.is_finite() || pressure <= 0. {
            return Self::default();
        }
        self.gains = self.gains.map(|gain| gain * pressure);
        if submerged {
            self.filter = self.filter.min(low_pass(UNDERWATER));
        }
        self
    }

    /// Full cover costs 12 dB and rolls off above 800 Hz. Leave a
    /// submerged path alone if its water filter already cuts more.
    pub fn occluded(mut self, share: f32) -> Self {
        if share > 0. && self.audible() {
            let fraction = share.min(1.);
            let gain = libm::powf(10., -0.6 * fraction);
            self.gains = self.gains.map(|g| g * gain);
            let closed = low_pass(800.).min(self.filter);
            self.filter *= libm::powf(closed / self.filter, fraction);
        }
        self
    }

    pub fn new(listener: &Listener, at: DVec3, relative_velocity: DVec3, muffled: bool) -> Self {
        let offset = at - listener.pos;
        let distance = offset.length() as f32;
        if !distance.is_finite()
            || distance >= REACH as f32
            || !relative_velocity.is_finite()
            || !listener.right.is_finite()
            || !listener.forward.is_finite()
        {
            return Self::default();
        }
        let falloff = Falloff {
            reference: 4.,
            max: REACH,
            ..Default::default()
        };
        let gains = ear_gains(listener, at, &falloff);
        // Delay the far ear by the extra way across the head (18 cm).
        let side = offset
            .normalize_or_zero()
            .dot(listener.right)
            .clamp(-1., 1.) as f32;
        let lag = side * RATE * 0.18 / AIR;
        // Solve for the earlier emission time assuming constant radial speed over
        // the flight. The moving read head supplies Doppler without a second pitch shift.
        let radial = (offset.normalize_or_zero().dot(relative_velocity) as f32).clamp(-110., 110.);
        let delay = RATE * distance / (AIR + radial);
        let cutoff = if muffled {
            UNDERWATER
        } else {
            16_000. / (1. + distance * 0.035)
        };
        Self {
            gains,
            lag,
            filter: low_pass(cutoff),
            delay,
            slope: radial / (AIR + radial),
        }
    }
}

pub(crate) fn low_pass(hz: f32) -> f32 {
    1. - libm::expf(-std::f32::consts::TAU * hz / RATE)
}

/// One mono generator's way to both ears. Allocate once, before playback starts.
pub struct Voice {
    history: Box<[f32]>,
    route: Route,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            history: vec![0.; HISTORY].into_boxed_slice(),
            route: Route::default(),
        }
    }
}

impl Voice {
    /// Forget the old world without replacing the delay buffer.
    pub fn reset(&mut self) {
        self.route.reset();
    }

    /// Returns true when the generator should start afresh.
    pub fn aim(&mut self, path: Path) -> bool {
        self.route.aim(path)
    }

    pub fn mix(&mut self, out: &mut [f32; 2], generate: impl FnOnce() -> f32) {
        let history = &mut self.history;
        self.route.mix(out, move |now| {
            history[now % HISTORY] = generate();
            move |then: usize| history[then % HISTORY]
        });
    }
}

// Generated sound needs a ring of past pressures. A recording already
// has that history. Both use the same path, delay and moving taps.
#[derive(Default)]
struct Route {
    written: usize,
    path: Path,
    delay: f64,
    gains: [f32; 2],
    lag: f32,
    low: [f32; 2],
    filter: f32,
    active: bool,
}

impl Route {
    fn reset(&mut self) {
        self.active = false;
        self.gains = [0.; 2];
        self.low = [0.; 2];
        self.written = 0;
    }

    fn aim(&mut self, path: Path) -> bool {
        let starts = !self.active && path.audible();
        if starts {
            self.delay = f64::from(path.delay);
            self.filter = path.filter;
            self.lag = path.lag;
            self.active = true;
            self.written = 0;
        }
        self.path = path;
        starts
    }

    fn mix<R: Fn(usize) -> f32>(&mut self, out: &mut [f32; 2], source: impl FnOnce(usize) -> R) {
        if !self.active {
            return;
        }
        let path = &mut self.path;
        let silent = !path.audible();
        // Fade out before moving the tap on a teleport. A new source starts with
        // empty history, without having to clear over a second of samples in a callback.
        let jump = (self.delay - f64::from(path.delay)).abs() > 0.08 * f64::from(RATE);
        if (silent || jump) && self.gains.iter().all(|&g| g < 0.00001) {
            self.active = false;
            self.low = [0.; 2];
            self.gains = [0.; 2];
            return;
        }
        let pressure = source(self.written);
        let read = |age: usize| {
            if age > self.written {
                0.
            } else {
                pressure(self.written - age)
            }
        };
        self.filter += 0.004 * (path.filter - self.filter);
        self.lag += 0.004 * (path.lag - self.lag);
        for (ear, lag) in [self.lag, -self.lag].into_iter().enumerate() {
            let delay = self.delay + f64::from(lag.max(0.));
            let tap = delay as usize;
            let frac = (delay - tap as f64) as f32;
            let sample = read(tap) * (1. - frac) + read(tap + 1) * frac;
            let target = if jump || self.written < tap {
                0.
            } else {
                path.gains[ear]
            };
            self.gains[ear] += 0.004 * (target - self.gains[ear]);
            self.low[ear] += self.filter * (sample - self.low[ear]);
            out[ear] += self.low[ear] * self.gains[ear];
        }
        self.written += 1;
        if !silent && !jump {
            // Predict between ticks. Spread the small error of the next fix over 40 ms.
            let slope = f64::from(path.slope);
            let fix = (f64::from(path.delay) - self.delay) / (0.04 * f64::from(RATE));
            self.delay =
                (self.delay + slope + fix.clamp(-0.15, 0.15)).clamp(0., (HISTORY - 32) as f64);
            path.delay = (path.delay + path.slope).max(0.);
        }
    }
}

/// Called at simulated 48 kHz. Neither method may wait, lock or allocate.
pub trait Scene {
    type Tick: Copy + Default + Send;
    fn tune(&mut self, tick: &Self::Tick);
    fn sample(&mut self) -> [f32; 2];
}

#[derive(Clone, Copy, Default)]
pub struct Mix {
    pub volume: f32,
    pub muted: bool,
    pub paused: bool,
    /// Simulated seconds per second. Use 1 to keep normal pitch.
    pub speed: f32,
    pub level: bool,
    pub cab: bool,
    pub underwater: bool,
}

pub type Sender<T> = triple_buffer::Input<(T, Mix)>;

/// The pause envelope runs in wall time. Everything before it, including echoes
/// and the propagation delay, slows down together.
pub struct Playback<S: Scene> {
    scene: S,
    inbox: triple_buffer::Output<(S::Tick, Mix)>,
    mix: Mix,
    previous: [f32; 2],
    next: [f32; 2],
    phase: f32,
    gain: f32,
    peak: f32,
    compressor: f32,
    low: [f32; 2],
    filter: f32,
    cutoff: f32,
}

impl<S: Scene> Playback<S> {
    pub fn new(scene: S) -> (Sender<S::Tick>, Self) {
        let (sender, inbox) = triple_buffer::triple_buffer(&Default::default());
        (
            sender,
            Self {
                scene,
                inbox,
                mix: Mix::default(),
                previous: [0.; 2],
                next: [0.; 2],
                phase: 1.,
                gain: 0.,
                peak: 0.,
                compressor: 1.,
                low: [0.; 2],
                filter: 1.,
                cutoff: 1.,
            },
        )
    }

    /// Whole interleaved stereo frames. Independent of the device block length.
    pub fn fill(&mut self, samples: &mut [f32]) {
        for block in samples.chunks_mut(256 * 2) {
            if self.inbox.update() {
                let (tick, mix) = self.inbox.output_buffer();
                self.scene.tune(tick);
                self.mix = *mix;
                if !self.mix.speed.is_finite() {
                    self.mix.speed = 1.;
                }
                if !self.mix.volume.is_finite() {
                    self.mix.volume = 0.;
                }
                self.cutoff = if mix.underwater {
                    low_pass(280.)
                } else if mix.cab {
                    low_pass(1250.)
                } else {
                    1.
                };
            }
            let m = self.mix;
            let target = if m.paused || m.muted {
                0.
            } else {
                m.volume.clamp(0., 1.)
            };
            for frame in block.as_chunks_mut::<2>().0 {
                self.gain += (target - self.gain).clamp(-1. / 900., 1. / 900.);
                if m.paused && self.gain == 0. {
                    frame.fill(0.);
                    continue;
                }
                if self.phase >= 1. {
                    self.previous = self.next;
                    self.next = self.scene.sample();
                    self.phase -= 1.;
                }
                self.filter += 0.004 * (self.cutoff - self.filter);
                let mut peak = 0_f32;
                for (i, low) in self.low.iter_mut().enumerate() {
                    let x = self.previous[i] + (self.next[i] - self.previous[i]) * self.phase;
                    *low += self.filter * (x - *low);
                    peak = peak.max(low.abs());
                }
                // Return to exact samples after slow motion, even if we left
                // it halfway between two. Slew back over at most 10 ms.
                if m.speed >= 1. {
                    self.phase = 1. + (self.phase - 0.002).max(0.);
                } else {
                    self.phase += m.speed.max(0.01);
                }
                // Linked channels preserve direction. Fast attack, slow recovery.
                self.peak = peak.max(self.peak * 0.99994);
                let compress = if m.level {
                    1.6 / (1. + 2. * self.peak)
                } else {
                    1.
                };
                self.compressor += 0.002 * (compress - self.compressor);
                let gain = self.gain * self.compressor;
                for (out, x) in frame.iter_mut().zip(self.low) {
                    // Soft knee, with headroom below full scale.
                    let y = gain * x;
                    *out = y / (1. + 1.2 * y * y).sqrt();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hundred_metres_is_a_delay_and_the_cab_and_water_cut_the_treble() {
        let arrival = |wet| {
            let mut voice = Voice::default();
            voice.aim(Path::new(
                &Listener::default(),
                DVec3::X * 100.,
                DVec3::ZERO,
                wet,
            ));
            let mut samples = [0.; 15_000];
            let mut far = None;
            for (i, s) in samples.iter_mut().enumerate() {
                let mut frame = [0.; 2];
                voice.mix(&mut frame, || f32::from(i == 500));
                if frame[0] > 0. {
                    far.get_or_insert(i);
                }
                *s = frame[1];
            }
            let first = samples.iter().position(|s| *s > 0.).unwrap();
            assert_eq!(first, 500 + (RATE * 100. / AIR) as usize);
            assert_eq!(far, Some(first + 25));
            samples.into_iter().fold(0., f32::max)
        };
        assert!(arrival(false) > 2. * arrival(true));
        let treble = |cab, underwater| {
            let (mut tx, mut play) = Playback::new(Tone(0));
            tx.write((
                (),
                Mix {
                    volume: 1.,
                    speed: 1.,
                    cab,
                    underwater,
                    ..Mix::default()
                },
            ));
            let mut pcm = [0.; 8192];
            play.fill(&mut pcm);
            pcm[8000..].iter().map(|x| x.abs()).sum::<f32>()
        };
        assert!(treble(false, false) > 4. * treble(true, false));
        assert!(treble(true, false) > 2. * treble(false, true));
    }

    #[test]
    fn a_solid_screen_costs_twelve_db_and_passes_low_notes() {
        let open = Path::new(&Listener::default(), -DVec3::Z * 8., DVec3::ZERO, false);
        let half = open.occluded(0.5);
        let shut = open.occluded(1.);
        assert!((shut.gains[0] / open.gains[0] - 0.25119).abs() < 0.0001);
        assert!((shut.filter - low_pass(800.)).abs() < 0.0001);
        assert!(shut.filter < half.filter && half.filter < open.filter);
        assert!(shut.gains[1] < half.gains[1] && half.gains[1] < open.gains[1]);
    }

    struct Tone(usize);
    impl Scene for Tone {
        type Tick = ();
        fn tune(&mut self, _: &()) {}
        fn sample(&mut self) -> [f32; 2] {
            self.0 += 1;
            [if self.0.is_multiple_of(2) { 0.5 } else { -0.5 }; 2]
        }
    }

    #[test]
    fn normal_speed_recovers_after_a_fractional_frame_and_bad_controls() {
        let (mut tx, mut play) = Playback::new(Tone(0));
        let mut samples = [0.; 4096];
        let mut mix = Mix {
            volume: f32::NAN,
            speed: f32::NAN,
            ..Mix::default()
        };
        tx.write(((), mix));
        play.fill(&mut samples);
        assert!(samples.iter().all(|&x| x == 0.));
        mix.volume = 1.;
        mix.speed = 0.25;
        tx.write(((), mix));
        play.fill(&mut samples[..6]);
        mix.speed = 1.;
        tx.write(((), mix));
        play.fill(&mut samples);
        assert_eq!(play.phase, 1.);
        assert!(samples[4095].abs() > 0.4);
    }

    #[test]
    fn pause_fades_then_freezes_but_muting_keeps_time() {
        let (mut tx, mut play) = Playback::new(Tone(0));
        let mut mix = Mix {
            volume: 1.,
            speed: 1.,
            ..Mix::default()
        };
        let mut pcm = [0.; 1920];
        tx.write(((), mix));
        play.fill(&mut pcm);
        assert!(pcm[1919].abs() > 0.4);
        mix.paused = true;
        tx.write(((), mix));
        play.fill(&mut pcm);
        assert_eq!(pcm[1919], 0.);
        let stopped = play.scene.0;
        play.fill(&mut pcm);
        assert_eq!(play.scene.0, stopped);
        mix.paused = false;
        mix.muted = true;
        tx.write(((), mix));
        play.fill(&mut pcm);
        assert_eq!(play.scene.0, stopped + 960);
        assert!(pcm.iter().all(|&x| x == 0.));
    }
}
