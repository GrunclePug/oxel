//! Convert water leaving the bodywork into short field recordings on the world thread.
//! Keep the clock and fractional drops between reports, including while a coat waits.
use crate::craft::{FLEET, Runoff, Shown};
use glam::{DQuat, DVec3};
use oxel_audio::live::{
    Path,
    calls::{Calls, Kind, Take},
};
use oxel_ground::Location;
use oxel_plants::math::Draw;

// About 30 cm of free fall. Retain the order of impacts within a
// quarter-second report from a stationary coat.
const FALL: f64 = 0.25;
const SEPARATE: f64 = 0.10;

#[derive(Default)]
pub(super) struct Drips {
    placed: u64,
    heard: Option<f64>,
    fraction: f64,
    last_drop: Option<f64>,
    trickle_until: f64,
    spray_until: f64,
    serial: u64,
    previous: Option<(Kind, u8)>,
    notes: Vec<Note>,
}

struct Note {
    serial: u64,
    start: f64,
    offset: DVec3,
    take: Take,
    pressure: f32,
}

impl Drips {
    pub fn hear(
        &mut self,
        now: f64,
        slot: usize,
        craft: &Shown,
        spray: f64,
        path: impl Fn(Location) -> Path,
        out: &mut Calls,
    ) {
        if self.heard.is_none() && craft.runoff.is_none() && spray <= 0. {
            return;
        }
        if self.placed != craft.placed || self.heard.is_some_and(|t| now < t) {
            *self = Self {
                placed: craft.placed,
                serial: self.serial,
                ..Default::default()
            };
        }
        let turn = DQuat::from_array(craft.turn);
        let previous = self.heard.replace(now);
        if previous != Some(now) {
            if let Some(water) = craft.runoff {
                let offset = turn.inverse() * DVec3::from(water.at.relative_to(craft.at));
                self.release(now, water, offset);
            }
            // A strike from the wheels in the ford, distinct from the
            // drips that follow it up the bank. A spray burst plays once.
            if spray > 1. && now >= self.spray_until {
                // Join a continuous wash at the end of the previous take.
                // Rounding each join up to a tick would accumulate drift.
                let continuing = previous.is_some_and(|t| t < self.spray_until)
                    && now - self.spray_until < SEPARATE;
                let start = if continuing { self.spray_until } else { now };
                let pressure = 0.034 * (spray / (spray + 240.)).sqrt();
                self.spray_until = self.play(Kind::Trickle, start, DVec3::ZERO, false, pressure);
            }
        }
        // Keep the pressure history through the longest possible flight.
        self.notes
            .retain(|note| now - note.start <= note.take.seconds() + 1.4);
        for note in &self.notes {
            let age = now - note.start;
            if age >= 0. {
                let at = craft.at.translated((turn * note.offset).to_array());
                let id = note
                    .serial
                    .wrapping_mul(FLEET.len() as u64)
                    .wrapping_add(slot as u64);
                out.push(id, path(at), note.take, age, note.pressure);
            }
        }
    }

    fn release(&mut self, now: f64, water: Runoff, offset: DVec3) {
        let Runoff {
            kg,
            diameter,
            seconds,
            ..
        } = water;
        let mass = 1000. * std::f64::consts::FRAC_PI_6 * diameter.powi(3);
        let drops = kg / mass;
        if !drops.is_finite() || drops <= 0. || !seconds.is_finite() || seconds <= 0. {
            return;
        }
        let period = seconds / drops;
        if !period.is_finite() || period <= 0. {
            return;
        }
        let total = self.fraction + drops;
        let whole = (total + 1e-9).floor();
        self.fraction = (total - whole).max(0.);
        if whole < 1. {
            return;
        }
        let last = now - self.fraction * period;
        let first = last - (whole - 1.) * period;
        // Skip all drops already represented by a run of water in one
        // jump. A wheel can shed millions of fine drops in a single report.
        let mut i = ((self.trickle_until.max(now - FALL - 0.046) - first - 1e-9) / period)
            .ceil()
            .max(0.);
        while i < whole {
            let at = first + i * period;
            let close = if i > 0. {
                period < SEPARATE - 1e-9
            } else {
                self.last_drop.is_some_and(|t| at - t < SEPARATE - 1e-9)
            };
            let start = at + FALL;
            let large = diameter >= 0.0035;
            // A single drop contributes its mass over the duration of
            // the recording. Give a cascade the same power per kg/s at
            // the transition, then compress sheets of water in the ford.
            let (kind, flow) = if close {
                (Kind::Trickle, kg / seconds)
            } else {
                (Kind::Drip, mass / Kind::Drip.take(0).seconds())
            };
            // Nearly linear power at a few drops/s. Compress above
            // one gram/s, up to a litre/s for a continuous wash.
            let power = (1000. * flow.min(1.)).ln_1p() / 1001_f64.ln();
            let end = self.play(kind, start, offset, large, 0.042 * power.sqrt());
            if close {
                self.trickle_until = end - FALL;
                i += ((end - start - 1e-9) / period).ceil().max(1.);
            } else {
                i += 1.;
            }
        }
        self.last_drop = Some(last);
    }

    fn play(&mut self, kind: Kind, start: f64, offset: DVec3, large: bool, pressure: f64) -> f64 {
        self.serial = self.serial.wrapping_add(1);
        // The second half of each bank has the fuller, lower drops.
        let split = kind.variants().div_ceil(2);
        let (base, n) = if large {
            (split, kind.variants() - split)
        } else {
            (0, split)
        };
        let mut draw = Draw(self.serial ^ self.placed.rotate_left(24));
        let mut index = (draw.next() * f64::from(n)) as u8 % n;
        if self.previous == Some((kind, base + index)) {
            index = (index + 1) % n;
        }
        self.previous = Some((kind, base + index));
        let take = kind.take(base + index);
        self.notes.push(Note {
            serial: self.serial,
            start,
            offset,
            take,
            pressure: pressure as f32,
        });
        // Overlap only the short fades at either end of the recording.
        start + take.seconds() - 0.045
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_audio::{Listener, SAMPLE_RATE, live::calls::Voices};

    fn release(diameter: f64, count: f64, seconds: f64) -> Runoff {
        Runoff {
            kg: 1000. * std::f64::consts::FRAC_PI_6 * diameter.powi(3) * count,
            at: Location::new(4., 0.4, 0.),
            diameter,
            seconds,
        }
    }

    #[test]
    fn size_and_elapsed_discharge_set_the_drops() {
        let schedule = |hz: usize, diameter, per_second: f64| {
            let mut d = Drips::default();
            let dt = 1. / hz as f64;
            for step in 1..=hz {
                d.release(
                    step as f64 * dt,
                    release(diameter, per_second * dt, dt),
                    DVec3::X,
                );
            }
            d.notes
                .iter()
                .map(|n| {
                    (
                        (n.start * f64::from(SAMPLE_RATE)).round() as i64,
                        n.take.seconds(),
                        n.pressure,
                    )
                })
                .collect::<Vec<_>>()
        };
        // The parked coat can deliver a quarter second of mass at once.
        let one = schedule(4, 0.004, 5.);
        let many = schedule(4, 0.004, 100.);
        assert_eq!(one.len(), 5);
        assert_eq!(one[0].0, 21_600);
        assert_eq!(one[4].0, 60_000);
        assert!((3..=4).contains(&many.len()));
        assert!(many[0].1 < 0.2 && many[1].1 > 0.4 && many[2].1 > 0.4);
        for hz in [30, 60, 144] {
            assert_eq!(one, schedule(hz, 0.004, 5.));
            assert_eq!(many, schedule(hz, 0.004, 100.));
            let small = schedule(hz, 0.002, 5.);
            assert!(small[0].2 < 0.4 * one[0].2);
            let mist = schedule(hz, 0.0005, 250_000_000.);
            assert!(mist.len() <= 4);
        }
    }

    #[test]
    fn a_stream_never_repeats_the_same_take_twice_running() {
        let mut d = Drips::default();
        let mut previous = None;
        for i in 0..64 {
            d.play(Kind::Trickle, i as f64, DVec3::ZERO, true, 0.02);
            assert_ne!(d.previous, previous);
            previous = d.previous;
        }
    }

    #[test]
    fn a_release_is_heard_once_and_fades_on_dry_ground() {
        let mut craft = Shown::new(&FLEET[0], Location::ZERO);
        let mut drops = Drips::default();
        let path = |at: Location| {
            Path::new(
                &Listener::default(),
                at.relative_to(Location::ZERO).into(),
                DVec3::ZERO,
                false,
            )
        };
        let mut voices = Voices::default();
        let mut power = [0.; 2];
        for i in 0..180 {
            let now = i as f64 / 60.;
            craft.runoff = (i == 1).then(|| release(0.004, 1., 1. / 60.));
            let mut calls = Calls::default();
            drops.hear(now, 0, &craft, 0., path, &mut calls);
            drops.hear(now, 0, &craft, 0., path, &mut Calls::default());
            voices.tune(&calls);
            for _ in 0..SAMPLE_RATE / 60 {
                let mut frame = [0.; 2];
                voices.mix(&mut frame, 1.);
                if !(15..=30).contains(&i) {
                    assert_eq!(frame, [0.; 2]);
                }
                for (sum, x) in power.iter_mut().zip(frame) {
                    *sum += x * x;
                }
            }
        }
        assert_eq!(drops.serial, 1);
        assert!(drops.notes.is_empty());
        assert!(power[0] > 0. && power[1] > 3. * power[0]);
    }

    #[test]
    fn crossing_a_ford_keeps_the_same_rhythm_at_each_step_rate() {
        let rhythm = |hz: usize| {
            let craft = Shown::new(&FLEET[0], Location::ZERO);
            let mut drops = Drips::default();
            let mut starts = Vec::new();
            for i in 0..=3 * hz {
                let now = i as f64 / hz as f64;
                let mut calls = Calls::default();
                let last = drops.serial;
                drops.hear(now, 0, &craft, 200., |_| Path::default(), &mut calls);
                if last != drops.serial {
                    let note = drops.notes.last().unwrap();
                    starts.push((note.start * f64::from(SAMPLE_RATE)).round() as i64);
                }
            }
            starts
        };
        let expected = rhythm(60);
        assert!(expected.len() > 5);
        assert_eq!(rhythm(30), expected);
        assert_eq!(rhythm(144), expected);
    }

    #[test]
    fn the_same_water_reaches_the_listener_at_each_step_rate() {
        // Collect a uniform flow in steps of different lengths. At 144 Hz
        // the audio blocks alternate between 333 and 334 stereo frames.
        let render = |hz: usize, rate: f64| {
            let mut craft = Shown::new(&FLEET[0], Location::ZERO);
            let mut drops = Drips::default();
            let mut voices = Voices::default();
            let mut energy = 0.;
            let mut peak = (0., 0);
            let clock = |i: usize| (i * SAMPLE_RATE as usize + hz / 2) / hz;
            for i in 0..4 * hz {
                let now = i as f64 / hz as f64;
                let dt = 1. / hz as f64;
                craft.runoff = (1..=3 * hz)
                    .contains(&i)
                    .then(|| release(0.004, rate * dt, dt));
                let mut calls = Calls::default();
                drops.hear(
                    now,
                    0,
                    &craft,
                    0.,
                    |at| {
                        Path::new(
                            &Listener::default(),
                            at.relative_to(Location::ZERO).into(),
                            DVec3::ZERO,
                            false,
                        )
                    },
                    &mut calls,
                );
                voices.tune(&calls);
                for frame in clock(i)..clock(i + 1) {
                    let mut out = [0.; 2];
                    voices.mix(&mut out, 1.);
                    let sum = out.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>();
                    energy += sum;
                    if sum > peak.0 {
                        peak = (sum, frame);
                    }
                }
            }
            (10. * energy.log10(), peak.1)
        };
        for rate in [5., 300.] {
            let (reference, peak) = render(60, rate);
            assert!(reference.is_finite());
            for hz in [30, 144] {
                let (energy, at) = render(hz, rate);
                println!(
                    "{rate} drops/s at {hz} Hz. Energy change {:+.3} dB, peak frame {at} vs {peak}",
                    energy - reference
                );
                assert!((energy - reference).abs() < 0.3);
                assert!(peak.abs_diff(at) <= 1);
            }
        }
        // The last few drops should not get louder when the run of
        // water breaks up. Compare just either side of the change.
        let change = render(60, 11.).0 - render(60, 9.).0;
        println!("9 to 11 drops/s: {change:+.2} dB");
        assert!(change.abs() < 3., "jump of {change:+.2} dB");
    }
}
