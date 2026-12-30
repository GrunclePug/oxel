//! Short mono field recordings, each on its own moving path to the listener.
//! Timing, activity and the choice of take belong to the simulation.
use super::{Path, RATE, Route};

/// Source credits and licences for the embedded calls.
pub const CREDIT: &str = include_str!("../../recordings/calls/NOTICES.md");

const LIMIT: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Blackbird,
    GreatTit,
    Robin,
    AmericanRobin,
    WhiteCrown,
    Chickadee,
    Raven,
    Mallard,
    Tawny,
    Horned,
    Frog,
    ChorusFrog,
    Cricket,
    Grasshopper,
    Wings,
    Drip,
    Trickle,
}

impl Kind {
    fn bank(self) -> &'static [u8] {
        match self {
            Self::Blackbird => include_bytes!("../../recordings/calls/blackbird.bank"),
            Self::GreatTit => include_bytes!("../../recordings/calls/great-tit.bank"),
            Self::Robin => include_bytes!("../../recordings/calls/robin.bank"),
            Self::AmericanRobin => include_bytes!("../../recordings/calls/american-robin.bank"),
            Self::WhiteCrown => include_bytes!("../../recordings/calls/white-crown.bank"),
            Self::Chickadee => include_bytes!("../../recordings/calls/chickadee.bank"),
            Self::Raven => include_bytes!("../../recordings/calls/raven.bank"),
            Self::Mallard => include_bytes!("../../recordings/calls/mallard.bank"),
            Self::Tawny => include_bytes!("../../recordings/calls/tawny.bank"),
            Self::Horned => include_bytes!("../../recordings/calls/horned.bank"),
            Self::Frog => include_bytes!("../../recordings/calls/frog.bank"),
            Self::ChorusFrog => include_bytes!("../../recordings/calls/chorus-frog.bank"),
            Self::Cricket => include_bytes!("../../recordings/calls/cricket.bank"),
            Self::Grasshopper => include_bytes!("../../recordings/calls/grasshopper.bank"),
            Self::Wings => include_bytes!("../../recordings/calls/wings.bank"),
            Self::Drip => include_bytes!("../../recordings/drips.bank"),
            Self::Trickle => include_bytes!("../../recordings/trickles.bank"),
        }
    }

    pub fn variants(self) -> u8 {
        self.bank()[1]
    }

    pub fn take(self, index: u8) -> Take {
        let bank = self.bank();
        let count = self.variants();
        let data = 2 + 4 * (usize::from(count) + 1);
        let offset = |i: u8| {
            let p = 2 + 4 * usize::from(i);
            data + u32::from_le_bytes([bank[p], bank[p + 1], bank[p + 2], bank[p + 3]]) as usize
        };
        let i = index % count;
        Take {
            pcm: &bank[offset(i)..offset(i + 1)],
            stride: usize::from(bank[0]),
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct Take {
    pcm: &'static [u8],
    stride: usize,
}

impl Take {
    fn frames(self) -> usize {
        self.pcm.len() / 2 * self.stride
    }

    pub fn seconds(self) -> f64 {
        self.frames() as f64 / f64::from(RATE)
    }

    fn pressure(self, frame: usize) -> f32 {
        if frame >= self.frames() {
            return 0.;
        }
        let i = frame / self.stride;
        let sample =
            |p: usize| f32::from(i16::from_le_bytes([self.pcm[p], self.pcm[p + 1]])) / 32768.;
        let a = sample(2 * i);
        let b = sample((2 * i + 2).min(self.pcm.len() - 2));
        let f = (frame % self.stride) as f32 / self.stride as f32;
        a + (b - a) * f
    }
}

#[derive(Clone, Copy, Default)]
struct Call {
    id: u64,
    path: Path,
    take: Take,
    frame: usize,
}

impl Call {
    fn level(&self) -> f32 {
        self.path.gains[0] + self.path.gains[1]
    }
}

#[derive(Clone, Copy, Default)]
pub struct Calls {
    calls: [Call; LIMIT],
    count: usize,
}

impl Calls {
    /// Keep the strongest paths. Give each utterance one stable id and
    /// its age at the source, including the time sound takes to travel.
    pub fn push(&mut self, id: u64, mut path: Path, take: Take, age: f64, gain: f32) {
        if !age.is_finite() || age < 0. || !gain.is_finite() || gain <= 0. || !path.audible() {
            return;
        }
        let frame = (age * f64::from(RATE)).round() as usize;
        if frame > take.frames() + path.delay as usize + 960 {
            return;
        }
        path.gains = path.gains.map(|v| v * gain);
        let next = Call {
            id,
            path,
            take,
            frame,
        };
        if self.count < LIMIT {
            self.calls[self.count] = next;
            self.count += 1;
        } else if let Some(quiet) = self
            .calls
            .iter_mut()
            .min_by(|a, b| a.level().total_cmp(&b.level()))
            && next.level() > quiet.level()
        {
            *quiet = next;
        }
    }
}

#[derive(Default)]
struct Playing {
    id: u64,
    route: Route,
    take: Take,
}

/// Leave space for the old set of paths to fade away on a cut.
#[derive(Default)]
pub struct Voices {
    playing: [Playing; 2 * LIMIT],
    count: usize,
}

impl Voices {
    pub fn tune(&mut self, snapshot: &Calls) {
        for voice in &mut self.playing[..self.count] {
            voice.route.aim(Path::default());
        }
        for call in &snapshot.calls[..snapshot.count] {
            if let Some(voice) = self.playing[..self.count]
                .iter_mut()
                .find(|v| v.id == call.id)
            {
                voice.route.aim(call.path);
            } else if self.count < self.playing.len() {
                let voice = &mut self.playing[self.count];
                voice.id = call.id;
                voice.take = call.take;
                voice.route.reset();
                voice.route.aim(call.path);
                voice.route.written = call.frame;
                self.count += 1;
            }
        }
    }

    pub fn mix(&mut self, out: &mut [f32; 2], gain: f32) {
        for i in (0..self.count).rev() {
            let voice = &mut self.playing[i];
            let take = voice.take;
            let route = &mut voice.route;
            // A stale snapshot must neither loop the take nor restart it.
            if route.written <= take.frames() + route.delay as usize + 960 {
                let mut frame = [0.; 2];
                route.mix(&mut frame, |_| |then| take.pressure(then));
                out[0] += gain * frame[0];
                out[1] += gain * frame[1];
                if route.active {
                    continue;
                }
            } else if route.path.audible() {
                continue;
            }
            self.count -= 1;
            self.playing.swap(i, self.count);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Kind::*, *};
    use crate::Listener;
    use glam::DVec3;

    #[test]
    fn every_phrase_has_quiet_ends_and_fits_the_budget() {
        let mut size = 0;
        for kind in [
            Blackbird,
            GreatTit,
            Robin,
            AmericanRobin,
            WhiteCrown,
            Chickadee,
            Raven,
            Mallard,
            Tawny,
            Horned,
            Frog,
            ChorusFrog,
            Cricket,
            Grasshopper,
            Wings,
        ] {
            size += kind.bank().len();
            assert!(kind.variants() >= 3);
            for i in 0..kind.variants() {
                let take = kind.take(i);
                assert!((0.25..8.).contains(&take.seconds()));
                assert_eq!(take.pressure(0), 0.);
                assert_eq!(take.pressure(take.frames() - 1), 0.);
                assert_eq!(take.pressure(take.frames()), 0.);
                let peak = (0..take.frames())
                    .step_by(take.stride)
                    .map(|n| take.pressure(n).abs())
                    .fold(0., f32::max);
                assert!((0.18..0.95).contains(&peak), "{kind:?} {i} peak {peak}");
            }
        }
        assert!(size < 5_000_000, "{size} bytes");
    }

    #[test]
    fn drops_and_trickles_start_and_stop_in_silence() {
        assert!(Drip.bank().len() + Trickle.bank().len() < 400_000);
        for kind in [Drip, Trickle] {
            assert!(kind.variants() >= 10);
            for i in 0..kind.variants() {
                let take = kind.take(i);
                assert_eq!(take.pressure(0), 0.);
                assert_eq!(take.pressure(take.frames() - 1), 0.);
                let seconds = if kind == Drip { 0.1..0.2 } else { 0.4..0.6 };
                assert!(seconds.contains(&take.seconds()));
                let peak = (0..take.frames())
                    .map(|n| take.pressure(n).abs())
                    .fold(0., f32::max);
                assert!((0.3..0.9).contains(&peak), "{kind:?} {i} peak {peak}");
            }
        }
    }

    #[test]
    fn a_call_travels_to_each_ear_once_and_obstacles_quieten_it() {
        let take = Chickadee.take(1);
        let play = |share| {
            let mut calls = Calls::default();
            let path = Path::new(&Listener::default(), DVec3::X * 34.3, DVec3::ZERO, false);
            calls.push(5, path.occluded(share), take, 0., 1.);
            let mut voices = Voices::default();
            let mut levels = [0.; 2];
            for n in 0..take.frames() * 2 {
                if n % 801 == 0 {
                    voices.tune(&calls);
                }
                let mut pair = [0.; 2];
                voices.mix(&mut pair, 1.);
                if n < 4799 || n >= take.frames() + 6000 {
                    assert_eq!(pair, [0.; 2]);
                }
                for (sum, x) in levels.iter_mut().zip(pair) {
                    *sum += x * x;
                }
            }
            levels
        };
        let [left, right] = play(0.);
        assert!((3. ..6.).contains(&(right / left)));
        assert!(play(1.)[1] < 0.01 * right);
    }
}
