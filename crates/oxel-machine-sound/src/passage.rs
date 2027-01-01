//! A path carries one or more recorded pressure traces. Separate the parts
//! that meet the ear at different times, such as a strike and returning drops.
mod chain;
mod mud;
mod wading;

use crate::motor::{RATE, noise};
pub(super) use chain::Bike;
pub(super) use mud::{Earth, Tread};
use oxel_audio::live::calls::{Kind, Take};
pub(super) use wading::Boots;

/// Draw without replacement. Even across a refill, don't choose the
/// gesture we just heard. The bank guard limits this to 31 takes.
#[derive(Default)]
struct Choices {
    left: u32,
    last: u32,
}

impl Choices {
    fn draw(&mut self, bank: Kind, seed: &mut u32) -> Take {
        if self.left == 0 {
            self.left = (1 << bank.variants()) - 1;
        }
        let mut choices = self.left & !self.last;
        noise(seed);
        for _ in 0..*seed % choices.count_ones() {
            choices &= choices - 1;
        }
        let index = choices.trailing_zeros();
        self.last = 1 << index;
        self.left &= !self.last;
        bank.take(index as u8)
    }
}

#[derive(Clone, Copy, Default)]
struct Layer {
    take: Take,
    gain: f32,
    rate: f32,
    start: usize,
    end: usize,
}

#[derive(Default)]
pub(super) struct Passage {
    layers: [Layer; 3],
    count: usize,
    frame: usize,
    pub length: usize,
}

impl Passage {
    fn add(&mut self, take: Take, gain: f32, rate: f32, delay: f32) {
        let start = (delay * RATE).round() as usize;
        let end = start + (take.seconds() * f64::from(RATE) / f64::from(rate)).ceil() as usize;
        self.layers[self.count] = Layer {
            take,
            gain,
            rate,
            start,
            end,
        };
        self.count += 1;
        self.length = self.length.max(end);
    }

    pub fn sample(&mut self) -> f32 {
        let frame = self.frame;
        self.frame += 1;
        let mut pressure = 0.;
        for layer in &self.layers[..self.count] {
            if (layer.start..layer.end).contains(&frame) {
                pressure += layer.gain
                    * layer
                        .take
                        .pressure_at((frame - layer.start) as f32 * layer.rate);
            }
        }
        pressure
    }
}

/// Only the overlapping tails occupy slots. Stay inside the callback's
/// fixed budget even when several patches leave the ground at once.
#[derive(Default)]
struct Overlap {
    active: usize,
    playing: [Passage; 8],
}

impl Overlap {
    fn add(&mut self, p: Passage) {
        if let Some(slot) = self.playing.get_mut(self.active) {
            *slot = p;
            self.active += 1;
        }
    }

    fn sample(&mut self) -> f32 {
        let mut pressure = 0.;
        for i in (0..self.active).rev() {
            let p = &mut self.playing[i];
            pressure += p.sample();
            if p.frame >= p.length {
                self.active -= 1;
                self.playing.swap(i, self.active);
            }
        }
        pressure
    }
}

/// Two overlapping, independently drawn segments of continuous motion.
/// Keep their positions in source frames so that pitch can move under load
/// without starting a new segment when the simulation sends a report.
#[derive(Default)]
pub(crate) struct Stream {
    choices: Choices,
    takes: [Take; 2],
    head: f32,
    previous: f32,
    next: f32,
    gain: f32,
    rate: f32,
}

impl Stream {
    fn sample(&mut self, bank: Kind, gain: f32, rate: f32, seed: &mut u32) -> f32 {
        if self.gain == 0. && gain == 0. {
            return 0.;
        }
        if self.gain == 0. {
            self.rate = rate;
        }
        crate::motor::follow(&mut self.gain, gain);
        crate::motor::follow(&mut self.rate, rate);
        if self.head >= self.next {
            self.takes[1] = self.takes[0];
            self.previous = self.head;
            self.takes[0] = self.choices.draw(bank, seed);
            self.head = 0.;
            // Both ends were faded over 30 ms by the packer.
            self.next = (self.takes[0].seconds() as f32 - 0.037) * RATE;
        }
        let p = self.takes[0].pressure_at(self.head) + self.takes[1].pressure_at(self.previous);
        self.head += self.rate;
        self.previous += self.rate;
        self.gain * p
    }
}
